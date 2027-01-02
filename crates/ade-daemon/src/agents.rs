//! The agents that this server can start, and the sessions that use them.
//!
//! The file of `--agents` says how to start each one, and holds everything that differs between
//! agents. There is no code here for one particular agent.

use std::collections::{BTreeMap, HashMap};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, RwLock};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use futures_util::future::join_all;
use serde::Deserialize;
use tokio::sync::{Notify, OwnedSemaphorePermit, Semaphore, mpsc, oneshot};
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use crate::changes::{self, Looks};
use crate::connected::{Asked, Connected, Verdict};
use crate::conversation::{Approval, Conversation, News, SecretAnswer, Taken};
use crate::copies::InUse;
use crate::describe::visible_line;
use crate::git::{self, Git, Place};
use crate::helpers::Helping;
use crate::images::Images;
use crate::last_use::{self, How, LastUses};
use crate::links::Links;
use crate::mcp::{self, Told, ToolCall, Tools};
use crate::model::{
    AgentCommand, Author, Begun, Content, Image, OfSchedule, Permission, ProposalState, Said,
    Session, Several, Status, When,
};
use crate::options::{self, Chosen, Offer};
use crate::outside::Outside;
use crate::process::Program;
use crate::processes::Running;
use crate::schedules::Alone;
use crate::store::{self, Cut, NewSession, Store, Work};
use crate::transcript::{Thinking, Transcript};
use crate::variables::Variables;
use crate::{
    back, branch, environment, files, log, project, project_commands, rules, side, worktrees,
};

/// How many agents may run at the same time.
pub const MAX_PROCESSES: usize = 4;
/// How long to wait for an idle agent to make room.
const ROOM_TIME: Duration = Duration::from_secs(5);
/// How long an idle agent may take to end.
const END_TIME: Duration = Duration::from_secs(15);
const MAX_TITLE: usize = 80;
pub const MAX_ICON: u64 = 64 * 1024;
pub const BUSY: &str = "The agent is still working. Wait until it is done, or stop it";
pub const FULL: &str = "4 agents are already working. Stop one, or wait until one is done";

/// What a session does that a limit has ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Then {
    /// It goes on when the limit ends.
    Wait,
    /// It goes on at once.
    Now,
    /// It does not go on by itself.
    Rest,
    /// The limit has ended. Only from ADE itself, and only for a session that still waits for that
    /// time.
    #[serde(skip)]
    Ended {
        until: i64,
        start: tokio::time::Instant,
    },
}

/// The first turn of a session, whose text is already saved.
pub struct First {
    pub transcript: Transcript,
    pub said: Said,
    pub received: Instant,
    /// The place for its agent, when somebody has made sure that there is one.
    pub room: Option<OwnedSemaphorePermit>,
}

/// What an app asks of a session.
pub enum Command {
    Begin(Box<First>),
    Prompt {
        said: Said,
        /// Counts only while the agent works.
        when: When,
        received: Instant,
        reply: Reply,
    },
    /// What is new at a request that somebody watches. Only while there is nothing else to do.
    FromOutside {
        said: Said,
        received: Instant,
        reply: Reply,
    },
    /// Takes back a message that waits.
    WaitingRemove {
        id: String,
        reply: Reply,
    },
    /// Sends a message that waits without more waiting.
    WaitingNow {
        id: String,
        reply: Reply,
    },
    /// Goes on with the messages that wait.
    WaitingResume {
        reply: Reply,
    },
    Answer {
        row_id: String,
        option_id: String,
        reply: Reply,
    },
    /// Answers a question. Without content, the user declined.
    Reply {
        row_id: String,
        content: Option<Content>,
        reply: Reply,
    },
    /// Chooses a model, or how hard it thinks.
    SetOption {
        option_id: String,
        value: String,
        reply: Reply,
    },
    /// Sends the last message again, if it waits for a sign-in.
    Retry {
        received: Instant,
        reply: Reply,
    },
    /// Goes on with a turn that the end of the last server cut off, at this time.
    GoOn {
        cut: Cut,
        start: tokio::time::Instant,
        reply: Reply,
    },
    /// A limit ended the last turn.
    AfterLimit {
        then: Then,
        reply: Reply,
    },
    Stop,
    /// A call of one of ADE's tools, from the agent.
    Tool {
        call: ToolCall,
        reply: oneshot::Sender<Told>,
    },
    /// An agent wants to call a tool of an app.
    App {
        asked: Asked,
        reply: oneshot::Sender<Verdict>,
    },
    /// The user answers a request for a secret.
    Secret {
        row_id: String,
        answer: SecretAnswer,
        reply: Taken,
    },
    /// The user answers a request to run a command.
    Approve {
        row_id: String,
        answer: Approval,
        reply: Taken,
    },
    /// The user sent what the agent wrote, or not.
    Propose {
        row_id: String,
        state: ProposalState,
        url: Option<String>,
        reply: Taken,
    },
    /// A command that the user approved went on, or has ended.
    News(News),
    /// From now on, the session counts as one that has read text of other people: nothing that was
    /// allowed for longer counts any more, and its agent ends. An error when it works.
    Guard {
        reply: Reply,
    },
    /// Gives up what is open, and forgets what counts only for this session, because the user
    /// settles it. An error when it works.
    Settle {
        reply: Reply,
    },
    /// The user edits an earlier message, so what came after it goes. With `now`, the files go back,
    /// too. An error when it works.
    GoBack {
        seen: back::Seen,
        now: Option<String>,
        reply: Reply,
    },
    /// Runs the commands that clean up, after the user has settled it. Not when it works again.
    CleanUp,
    /// Ends the agent of a run of a schedule, with everything that is still open. An error when it
    /// works.
    EndRun {
        reply: Reply,
    },
    /// Ends an idle agent, because another one needs the room, or because it does not know about
    /// a sign-in or sign-out.
    Release,
    /// Ends an idle agent, because its folder goes away. An error when it works.
    End {
        reply: Reply,
    },
}

/// An error is for the user to read.
pub type Reply = oneshot::Sender<Result<(), String>>;

/// How many calls of an agent can wait until its session looks at them.
const MAX_CALLS: usize = 16;

struct Contact {
    agent: String,
    commands: mpsc::Sender<Command>,
    /// Calls of the agent. They have their own queue, so that they never fill the one of the user,
    /// who may want to stop it.
    calls: mpsc::Sender<Command>,
    /// Since when its agent runs without work. Nothing if it works, or if there is no agent.
    idle: Arc<Mutex<Option<Instant>>>,
    /// The session was deleted, so nobody looks at its folder any more.
    gone: CancellationToken,
    thinking: Thinking,
}

/// What the user asks for in a new session.
pub struct Task {
    pub agent: String,
    pub folder: String,
    pub text: String,
    pub images: Vec<Image>,
    /// Work in a separate copy of the project.
    pub worktree: bool,
    pub options: Chosen,
    /// What other people wrote, with a title for the session.
    pub outside: Option<(String, Outside)>,
    /// Another agent asks for it, and not the user.
    pub begin: Option<Begin>,
    pub begun: Begun,
    /// A schedule asks for it, and nobody is there.
    pub schedule: Option<OfSchedule>,
}

/// A session that can begin.
struct Ready {
    new: NewSession,
    copy: Option<worktrees::Copy>,
    said: Said,
    /// The task can repeat what other people wrote.
    guarded: bool,
    received: Instant,
    room: Option<OwnedSemaphorePermit>,
}

impl Ready {
    async fn give_up(self) {
        if let Some(copy) = self.copy {
            copy.remove().await;
        }
    }
}

/// How a helper begins. `docs/helpers.md` is the contract.
pub struct Begin {
    /// The session whose agent asked.
    pub asker: String,
    pub title: String,
    /// The name of the project, because the folder can be a copy with another one.
    pub project: String,
    /// Its key.
    pub key: Option<String>,
    /// The code of that session as it was then.
    pub commit: String,
    /// The task can repeat what other people wrote.
    pub guarded: bool,
}

/// An agent that this server can start.
#[derive(Clone)]
pub struct Known {
    pub program: Arc<Program>,
    /// Its picture, as an address.
    pub icon: Option<String>,
    /// It stands in the file of `--agents`, which comes before what ADE installed.
    pub of_file: bool,
}

impl Known {
    /// Tells it from another program with the same id.
    pub fn print(&self) -> String {
        match self.of_file {
            true => last_use::print_of(&self.program),
            false => last_use::INSTALLED.to_owned(),
        }
    }
}

pub struct Agents {
    known: RwLock<BTreeMap<String, Known>>,
    /// The folder for separate copies of projects.
    pub worktrees: PathBuf,
    pub in_use: InUse,
    pub images: Images,
    pub looks: Looks,
    pub store: Arc<Store>,
    pub tasks: TaskTracker,
    pub stop: CancellationToken,
    pub variables: Variables,
    /// The agents that may use ADE's tools now.
    pub tools: Arc<Tools>,
    /// The apps whose tools agents can use.
    pub connected: Arc<Connected>,
    /// The way to other servers. It is there before the first session.
    pub links: OnceLock<Arc<Links>>,
    /// What the runs of schedules say about themselves.
    pub alone: Arc<Alone>,
    /// The agents that work for another one now.
    pub helping: Arc<Helping>,
    /// What all servers of the group agreed on.
    pub rules: rules::Current,
    /// How each agent went the last time.
    pub last_uses: Arc<LastUses>,
    /// The process of each agent that runs.
    pub running: Arc<Running>,
    /// Held while a side chat begins, is asked or ends, and while one of several is kept.
    held: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    room: Arc<Semaphore>,
    /// Held while somebody takes several places, so that two don't get half of them each.
    taking: tokio::sync::Mutex<()>,
    contacts: Mutex<HashMap<String, Contact>>,
    /// The last sign-in for each agent.
    claims: Mutex<HashMap<String, Claimed>>,
    /// How long a sign-in may go on without success.
    pub sign_in_time: Duration,
}

/// What is needed to make `Agents`.
pub struct Parts<'a> {
    /// The file of `--agents`.
    pub file: Option<&'a Path>,
    pub worktrees: PathBuf,
    pub store: Arc<Store>,
    pub images: Images,
    pub tasks: TaskTracker,
    pub stop: CancellationToken,
    pub sign_in_time: Duration,
    pub variables: Variables,
    pub tools: Tools,
    pub connected: Connected,
}

struct Claimed {
    closing: CancellationToken,
    ended: CancellationToken,
    resting: Arc<Mutex<bool>>,
}

/// The right to sign in to an agent. Only one sign-in at a time has it.
pub struct Claim {
    pub agent: String,
    /// Cancelled when the sign-in has to end. After that, the next one may be opened.
    pub closing: CancellationToken,
    ended: CancellationToken,
    /// Only waits for the user, so it can end when a message needs its place.
    resting: Arc<Mutex<bool>>,
    previous: Option<CancellationToken>,
}

impl Claim {
    pub fn rest(&self) {
        *lock(&self.resting) = true;
    }

    /// Call this before starting anything. False when the sign-in has to end instead.
    pub fn wake(&self) -> bool {
        *lock(&self.resting) = false;
        !self.closing.is_cancelled()
    }

    /// Waits until the sign-in before this one has ended everything.
    pub async fn previous_ended(&self) {
        if let Some(previous) = &self.previous {
            previous.cancelled().await;
        }
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        self.closing.cancel();
        self.ended.cancel();
    }
}

impl Agents {
    pub fn new(parts: Parts<'_>) -> Result<Self> {
        let Parts { file, .. } = parts;
        let programs: BTreeMap<String, Program> = match file {
            Some(file) => {
                let json = std::fs::read(file)
                    .with_context(|| format!("cannot read {}", file.display()))?;
                serde_json::from_slice(&json)
                    .with_context(|| format!("{} is not a list of agents", file.display()))?
            }
            None => BTreeMap::new(),
        };
        for (id, program) in &programs {
            for name in &program.env {
                environment::check_passed(name)
                    .map_err(|problem| anyhow!("the agent {id} has a wrong env: {problem}"))?;
            }
        }
        let folder = file.and_then(Path::parent).unwrap_or(Path::new(""));
        let icon_of = |id: &str, program: &Program| {
            let icon = read_icon(&folder.join(program.icon.as_ref()?));
            let icon = icon.map_err(|error| {
                log(format_args!("cannot use the icon of {id}: {error:#}"));
            });
            icon.ok()
        };
        let known = programs.into_iter().map(|(id, program)| {
            let known = Known {
                icon: icon_of(&id, &program),
                program: Arc::new(program),
                of_file: true,
            };
            (id, known)
        });
        Ok(Self {
            known: RwLock::new(known.collect()),
            worktrees: parts.worktrees,
            in_use: InUse::default(),
            images: parts.images,
            looks: Looks::default(),
            last_uses: Arc::new(LastUses::new(Arc::clone(&parts.store), parts.tasks.clone())),
            running: Arc::default(),
            held: Mutex::default(),
            store: parts.store,
            tasks: parts.tasks,
            stop: parts.stop,
            variables: parts.variables,
            tools: Arc::new(parts.tools),
            connected: Arc::new(parts.connected),
            links: OnceLock::new(),
            alone: Arc::default(),
            helping: Arc::default(),
            rules: rules::Current::default(),
            room: Arc::new(Semaphore::new(MAX_PROCESSES)),
            taking: tokio::sync::Mutex::default(),
            contacts: Mutex::default(),
            claims: Mutex::default(),
            sign_in_time: parts.sign_in_time,
        })
    }

    /// Each agent with its id.
    pub fn list(&self) -> Vec<(String, Known)> {
        let known = self.known.read().unwrap_or_else(PoisonError::into_inner);
        let all = known.iter();
        all.map(|(id, known)| (id.clone(), known.clone())).collect()
    }

    pub fn known(&self, id: &str) -> Option<Known> {
        let known = self.known.read().unwrap_or_else(PoisonError::into_inner);
        known.get(id).cloned()
    }

    /// Adds or changes an agent that ADE installed. Sessions that run keep what they have.
    pub fn put(&self, id: &str, program: Program, icon: Option<String>) {
        let mut all = self.known.write().unwrap_or_else(PoisonError::into_inner);
        if all.get(id).is_some_and(|known| known.of_file) {
            return;
        }
        let known = Known {
            program: Arc::new(program),
            icon,
            of_file: false,
        };
        all.insert(id.to_owned(), known);
    }

    /// Gives a picture to an agent that ADE installed.
    pub fn draw(&self, id: &str, icon: &str) {
        let mut all = self.known.write().unwrap_or_else(PoisonError::into_inner);
        if let Some(known) = all.get_mut(id).filter(|known| !known.of_file) {
            known.icon = Some(icon.to_owned());
        }
    }

    /// Takes an agent away that ADE installed. Nothing new starts with it.
    pub fn take(&self, id: &str) -> Option<Known> {
        let mut all = self.known.write().unwrap_or_else(PoisonError::into_inner);
        if all.get(id)?.of_file {
            return None;
        }
        all.remove(id)
    }

    /// Puts back what `take` gave.
    pub fn give_back(&self, id: &str, known: Known) {
        let mut all = self.known.write().unwrap_or_else(PoisonError::into_inner);
        all.entry(id.to_owned()).or_insert(known);
    }

    /// The agent of a session by its id, and the key of its project.
    pub fn who(&self, session: &str) -> Option<(String, Option<String>)> {
        let sessions = self.store.sessions();
        let sessions = sessions.borrow();
        let entry = sessions.get(session)?;
        Some((entry.session.agent.clone(), entry.project_key.clone()))
    }

    /// The project of a session, by its key.
    pub fn project_of(&self, session: &str) -> Option<String> {
        let sessions = self.store.sessions();
        let sessions = sessions.borrow();
        sessions.get(session)?.project_key.clone()
    }

    pub fn program(&self, id: &str) -> Option<Arc<Program>> {
        self.known(id).map(|known| known.program)
    }

    /// Notes how an agent went.
    pub fn note_use(&self, id: &str, how: How) {
        if let Some(known) = self.known(id) {
            self.last_uses.note(id, &known.print(), how);
        }
    }

    /// Whether an agent may get a text that other people wrote. An error is for the user to read.
    pub fn may_read(&self, agent: &str) -> Result<(), String> {
        match self.program(agent).as_deref() {
            Some(Program {
                ask_mode: None,
                name,
                ..
            }) => Err(format!(
                "{name} decides by itself when to ask. So ADE gives it no text that other people \
                 wrote"
            )),
            _ => Ok(()),
        }
    }

    /// Gives nothing while a sign-in for this agent is open, in any app.
    pub fn claim(&self, agent: &str) -> Option<Claim> {
        let mut claims = lock(&self.claims);
        let previous = match claims.get(agent) {
            Some(last) if !last.closing.is_cancelled() => return None,
            last => last.map(|last| last.ended.clone()),
        };
        let claim = Claim {
            agent: agent.to_owned(),
            closing: self.stop.child_token(),
            ended: CancellationToken::new(),
            resting: Arc::default(),
            previous,
        };
        let claimed = Claimed {
            closing: claim.closing.clone(),
            ended: claim.ended.clone(),
            resting: Arc::clone(&claim.resting),
        };
        claims.insert(agent.to_owned(), claimed);
        Some(claim)
    }

    /// Ends the idle processes of an agent. Their sessions can continue later.
    pub fn release(&self, agent: &str) {
        for contact in lock(&self.contacts).values() {
            if contact.agent == agent {
                // A session with a full queue has work, and working ones are left alone.
                let _ = contact.commands.try_send(Command::Release);
            }
        }
    }

    /// Makes a session and starts its first turn. An outer error is for the log, and an inner one
    /// for the user to read.
    pub async fn create(self: &Arc<Self>, task: Task) -> Result<Result<Session, String>> {
        match self.prepare(task, None).await? {
            Ok(ready) => {
                let mut begun = self.begin(vec![ready]).await?;
                Ok(Ok(begun.pop().context("no session began")?))
            }
            Err(problem) => Ok(Err(problem)),
        }
    }

    /// The same task for several agents: all of them start, or none. Each works in a copy of its
    /// own, and all copies begin with the same commit. `rooms` has a place for each.
    pub async fn create_several(
        self: &Arc<Self>,
        tasks: Vec<Task>,
        rooms: Vec<OwnedSemaphorePermit>,
    ) -> Result<Result<Vec<Session>, String>> {
        let id = crate::random_id();
        let mut all: Vec<Ready> = Vec::with_capacity(tasks.len());
        for (task, room) in tasks.into_iter().zip(rooms) {
            let base = all.first().and_then(|first| first.new.base.clone());
            let name = self
                .known(&task.agent)
                .map(|agent| agent.program.name.clone());
            let problem = match self.prepare(task, base).await {
                Ok(Ok(mut ready)) => {
                    let base = ready.new.base.as_deref().unwrap_or_default();
                    ready.new.several = Some(Several {
                        id: id.clone(),
                        title: ready.new.title.clone(),
                        base: base.get(..7).unwrap_or(base).to_owned(),
                        at: all.len(),
                    });
                    ready.room = Some(room);
                    all.push(ready);
                    continue;
                }
                Ok(Err(problem)) => Ok(Err(match name {
                    Some(name) => format!("{name}: {problem}"),
                    None => problem,
                })),
                Err(error) => Err(error),
            };
            for ready in all {
                ready.give_up().await;
            }
            return problem;
        }
        self.begin(all).await.map(Ok)
    }

    /// Checks a task, and makes the copy for it. Nobody sees anything of it yet.
    async fn prepare(
        self: &Arc<Self>,
        task: Task,
        base: Option<String>,
    ) -> Result<Result<Ready, String>> {
        let received = Instant::now();
        let agent = task.agent;
        let (named, outside) = task.outside.unzip();
        let said = Said {
            text: task.text,
            images: task.images,
            outside,
            from: task.begin.as_ref().map(|_| Author::Asker),
            ..Said::default()
        };
        if self.program(&agent).is_none() {
            return Ok(Err(format!("this server has no agent \"{agent}\"")));
        }
        let Some(mut title) = title(&said) else {
            return Ok(Err("write a task first".to_owned()));
        };
        let mut own_title = true;
        let named = named
            .or_else(|| task.begin.as_ref().map(|begin| begin.title.clone()))
            .or_else(|| task.schedule.as_ref().map(|schedule| schedule.name.clone()));
        if let Some(named) = named.as_deref().map(visible_line)
            && !named.trim().is_empty()
        {
            title = short_title(named.trim());
            own_title = false;
        }
        if let Some(outside) = &said.outside
            && let Err(problem) = outside.check().and_then(|()| self.may_read(&agent))
        {
            return Ok(Err(problem));
        }
        let mut begun = task.begun;
        // The app sees it in the session.
        if self.rules.get().always_ask {
            begun.permission = Permission::Ask;
        }
        if begun.permission == Permission::Edits {
            if !task.worktree {
                return Ok(Err(EDITS_NEED_A_COPY.to_owned()));
            }
            if self.program(&agent).is_none_or(|p| p.ask_mode.is_none()) {
                return Ok(Err(EDITS_NEED_ASKING.to_owned()));
            }
        }
        let guarded = task.begin.as_ref().is_some_and(|begin| begin.guarded);
        if guarded && let Err(problem) = self.may_read(&agent) {
            return Ok(Err(problem));
        }
        let folder = match check_folder(&task.folder) {
            Ok(folder) => folder,
            Err(problem) => return Ok(Err(problem)),
        };
        let offers = self.offers(&agent).await?;
        if let Err(problem) = options::check(&offers, &task.options) {
            return Ok(Err(problem));
        }
        let model = if task.options.is_empty() {
            None
        } else {
            options::model_name(&options::with_choices(offers, &task.options))
        };
        let project = match &task.begin {
            Some(begin) => begin.project.clone(),
            None => {
                let name = Path::new(&folder).file_name().unwrap_or_default();
                name.to_string_lossy().into_owned()
            }
        };
        let mut new = NewSession {
            project,
            title,
            own_title,
            agent,
            // Before there is a copy, which has the key of its project.
            project_key: match &task.begin {
                Some(begin) => begin.key.clone(),
                None => project::key(Path::new(&folder)),
            },
            tool_server: mcp::new_server_name(),
            link: None,
            asker: task.begin.as_ref().map(|begin| begin.asker.clone()),
            side: false,
            schedule: task.schedule,
            several: None,
            begun,
            folder,
            worktree: task.worktree,
            branch: None,
            base: None,
            chosen: task.options,
            model,
            copy: None,
            prepare: false,
        };
        // The code of a helper comes from an agent, and nobody has looked at it.
        if task.worktree
            && task.begin.is_none()
            && let Some(key) = &new.project_key
        {
            let known = project_commands::of(self, key).await?;
            new.prepare = known.problem.is_some()
                || known
                    .into_those(project_commands::When::NewCopy)
                    .next()
                    .is_some();
        }
        let copy = if task.worktree {
            let folder = Path::new(&new.folder);
            let made = worktrees::make(
                self,
                &new.project,
                folder,
                &new.title,
                match task.begin.map(|begin| begin.commit).or(base) {
                    Some(commit) => worktrees::From::Commit(commit),
                    None => worktrees::From::Head,
                },
            );
            let copy = match made.await {
                Ok(copy) => copy,
                Err(problem) => return Ok(Err(problem)),
            };
            new.folder = copy.folder.to_string_lossy().into_owned();
            new.copy = copy.top.to_str().map(str::to_owned);
            new.branch = Some(copy.branch.clone());
            new.base = Some(copy.base.clone());
            Some(copy)
        } else {
            // If Git does not answer now, the first look finds out.
            if let Ok(place) = place(Path::new(&new.folder)).await {
                let (head, branch) = place.map_or((None, None), |p| (p.head, p.branch));
                new.base = Some(head.unwrap_or_default());
                new.branch = branch;
            }
            None
        };

        Ok(Ok(Ready {
            new,
            copy,
            said,
            guarded,
            received,
            room: None,
        }))
    }

    /// Saves the sessions, all or none, and starts them.
    async fn begin(self: &Arc<Self>, all: Vec<Ready>) -> Result<Vec<Session>> {
        let (mut works, mut firsts, mut copies) = (Vec::new(), Vec::new(), Vec::new());
        for ready in all {
            let id = format!("live-{}", crate::random_id());
            let said = ready.said;
            let mut transcript = Transcript::default();
            transcript.user(&said);
            let work = Work {
                create: Some(ready.new),
                guard: said.outside.is_some() || ready.guarded,
                item: said
                    .outside
                    .as_ref()
                    .and_then(|outside| outside.item.clone()),
                ..transcript.take()
            };
            works.push((id.clone(), work));
            let first = First {
                transcript,
                said,
                received: ready.received,
                room: ready.room,
            };
            firsts.push((id, first));
            copies.extend(ready.copy);
        }
        if let Err(problem) = self.store.create(works).await {
            for copy in copies {
                copy.remove().await;
            }
            return Err(anyhow!(problem));
        }
        let mut sessions = Vec::with_capacity(firsts.len());
        for (id, first) in firsts {
            let session = self.session(&id).context("the new session is missing")?;
            self.contact(&id, Some(first));
            sessions.push(session);
        }
        Ok(sessions)
    }

    /// What this agent offered for its last new session.
    pub async fn offers(&self, agent: &str) -> Result<Vec<Offer>> {
        let agent = agent.to_owned();
        let read = self
            .store
            .read(move |conn| store::read_offers(conn, &agent));
        read.await
    }

    /// What can be chosen in a session, with the user's choices.
    pub async fn session_offers(&self, id: &str) -> Result<Vec<Offer>> {
        let Some(num) = self.store.session_num(id) else {
            return Ok(Vec::new());
        };
        let live = self.store.read(move |conn| store::read_live(conn, num));
        let Some(live) = live.await? else {
            return Ok(Vec::new());
        };
        let offers = match live.offers {
            Some(offers) => offers,
            None => {
                let agent = self.session(id).map(|session| session.agent);
                self.offers(&agent.unwrap_or_default()).await?
            }
        };
        Ok(options::with_choices(offers, &live.chosen))
    }

    /// Checks the files that the user chose for a message. An error is for the user to read.
    pub async fn check_files(&self, id: &str, paths: &[String]) -> Result<(), String> {
        if paths.is_empty() {
            return Ok(());
        }
        let folder = self.session(id).and_then(|session| session.folder);
        let folder = folder.ok_or("this session has no folder")?;
        let paths = paths.to_vec();
        let checking =
            tokio::task::spawn_blocking(move || files::check_chosen(Path::new(&folder), &paths));
        checking
            .await
            .unwrap_or_else(|_| Err("ADE cannot look at these files".to_owned()))
    }

    /// The commands that the agent of a session announced last.
    pub async fn session_commands(&self, id: &str) -> Result<Vec<AgentCommand>> {
        let Some(num) = self.store.session_num(id) else {
            return Ok(Vec::new());
        };
        self.store
            .read(move |conn| store::read_commands(conn, num))
            .await
    }

    pub fn session(&self, id: &str) -> Option<Session> {
        let sessions = self.store.sessions();
        let sessions = sessions.borrow();
        sessions.get(id).map(|entry| entry.session.clone())
    }

    /// Whether a session works with this agent now.
    pub fn is_working(&self, agent: &str) -> bool {
        let sessions = self.store.sessions();
        let sessions = sessions.borrow();
        sessions.values().any(|entry| {
            let session = &entry.session;
            session.live && session.agent == agent && session.status != Status::Done
        })
    }

    /// Whether a real agent answers in this session.
    pub fn is_live(&self, id: &str) -> bool {
        let sessions = self.store.sessions();
        sessions.borrow().get(id).is_some_and(|e| e.session.live)
    }

    /// Passes a command to a live session, and starts looking after it if nobody does yet.
    pub fn send(self: &Arc<Self>, id: &str, command: Command) -> Result<()> {
        if matches!(command, Command::Stop)
            && let Some(side) = side::of(self, id)
        {
            // Who stops a session wants nothing of it to go on.
            let _ = self.send(&side.id, Command::Stop);
        }
        let (commands, calls) = self.contact(id, None);
        let queue = match command {
            Command::Tool { .. } | Command::App { .. } => calls,
            _ => commands,
        };
        if queue.try_send(command).is_err() {
            bail!("the server is too busy for this");
        }
        Ok(())
    }

    /// Lets one request at a time make or delete the side chat of a session, or keep one of the
    /// sessions that got the same task.
    pub fn lock_of(&self, id: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut all = lock(&self.held);
        all.retain(|_, held| Arc::strong_count(held) > 1);
        Arc::clone(all.entry(id.to_owned()).or_default())
    }

    pub fn contact(
        self: &Arc<Self>,
        id: &str,
        first: Option<First>,
    ) -> (mpsc::Sender<Command>, mpsc::Sender<Command>) {
        let mut contacts = lock(&self.contacts);
        if let Some(contact) = contacts.get(id) {
            let (commands, calls) = (contact.commands.clone(), contact.calls.clone());
            // Somebody was faster, such as a stop in the moment after the text was saved.
            if let Some(first) = first {
                let begin = Command::Begin(Box::new(first));
                let commands = commands.clone();
                self.tasks.spawn(async move { commands.send(begin).await });
            }
            return (commands, calls);
        }
        let (commands, queue) = mpsc::channel(64);
        let (calls, called) = mpsc::channel(MAX_CALLS);
        let idle = Arc::default();
        let gone = CancellationToken::new();
        let thinking = Thinking::default();
        let contact = Contact {
            agent: self.session(id).map(|s| s.agent).unwrap_or_default(),
            commands: commands.clone(),
            calls: calls.clone(),
            idle: Arc::clone(&idle),
            gone: gone.clone(),
            thinking: thinking.clone(),
        };
        contacts.insert(id.to_owned(), contact);
        // Tracked, so that the server waits for its agent to end.
        let look = Arc::new(Notify::new());
        look.notify_one();
        // A side chat changes nothing, and the session that it is about looks at the same folder.
        if !self.session(id).is_some_and(|session| session.side) {
            self.tasks.spawn(changes::watch(
                Arc::clone(self),
                id.to_owned(),
                Arc::clone(&look),
                gone,
            ));
        }
        let conversation = Conversation::new(
            Arc::clone(self),
            id.to_owned(),
            queue,
            called,
            idle,
            look,
            thinking,
        );
        self.tasks.spawn(conversation.run(first));
        (commands, calls)
    }

    /// Nobody looks after these sessions any more, because they are deleted.
    pub fn forget(&self, ids: &[String]) {
        let mut contacts = lock(&self.contacts);
        for contact in ids.iter().filter_map(|id| contacts.remove(id)) {
            contact.gone.cancel();
        }
    }

    /// Ends the agent of a session that has no work. An error is for the user to read.
    pub async fn end_idle(&self, id: &str) -> Result<(), String> {
        self.ask_idle(id, |reply| Command::End { reply }).await
    }

    /// Gives up what a session has open, before the user settles it.
    pub async fn settle(&self, id: &str) -> Result<(), String> {
        self.ask_idle(id, |reply| Command::Settle { reply }).await
    }

    /// Ends the agent of a run of a schedule. An error when it works.
    pub async fn end_run(&self, id: &str) -> Result<(), String> {
        self.ask_idle(id, |reply| Command::EndRun { reply }).await
    }

    /// Notes that text of other people comes into a session, before it does.
    pub async fn guard(self: &Arc<Self>, id: &str) -> Result<(), String> {
        const BUSY: &str = "ADE is busy. Try again";
        let (reply, guarded) = oneshot::channel();
        let sent = self.send(id, Command::Guard { reply });
        sent.map_err(|_| BUSY)?;
        match tokio::time::timeout(END_TIME, guarded).await {
            Ok(Ok(guarded)) => guarded,
            _ => Err(BUSY.to_owned()),
        }
    }

    /// What the agent of this session thinks in this row, as long as ADE has it in memory.
    pub fn thinks(&self, id: &str, row_id: &str) -> Option<String> {
        let contacts = lock(&self.contacts);
        contacts.get(id)?.thinking.read(row_id)
    }

    /// Asks a session for something, if anyone looks after it.
    async fn ask_idle(
        &self,
        id: &str,
        command: impl FnOnce(Reply) -> Command,
    ) -> Result<(), String> {
        let commands = lock(&self.contacts)
            .get(id)
            .map(|contact| contact.commands.clone());
        let Some(commands) = commands else {
            return Ok(());
        };
        let (reply, ended) = oneshot::channel();
        let busy = "A session in this folder is busy. Try again";
        commands.try_send(command(reply)).map_err(|_| busy)?;
        match tokio::time::timeout(END_TIME, ended).await {
            Ok(Ok(ended)) => ended,
            _ => Err(busy.to_owned()),
        }
    }

    /// Finds room for one more process. If there is none, the agent that was idle for the longest
    /// time ends. Its session can continue later.
    pub async fn room(&self) -> Option<OwnedSemaphorePermit> {
        if let Ok(place) = Arc::clone(&self.room).try_acquire_owned() {
            return Some(place);
        }
        let longest = {
            let contacts = lock(&self.contacts);
            let longest = contacts
                .values()
                .filter_map(|contact| Some(((*lock(&contact.idle))?, contact)))
                .min_by_key(|(since, _)| *since);
            longest.map(|(_, contact)| {
                // So that the next one who looks for room takes another one.
                *lock(&contact.idle) = None;
                contact.commands.clone()
            })
        };
        longest?.try_send(Command::Release).ok()?;
        self.next_room().await
    }

    /// Finds room for so many processes, or for none. Otherwise says how many have room.
    pub async fn rooms(&self, count: usize) -> Result<Vec<OwnedSemaphorePermit>, usize> {
        let _alone = self.taking.lock().await;
        let free = self.free();
        if free < count {
            return Err(free);
        }
        let rooms = join_all((0..count).map(|_| self.room())).await;
        // Somebody else can have taken one in the meantime.
        let rooms: Vec<_> = rooms.into_iter().flatten().collect();
        match rooms.len() {
            found if found < count => Err(found),
            _ => Ok(rooms),
        }
    }

    /// How many agents can begin to work now.
    fn free(&self) -> usize {
        let contacts = lock(&self.contacts);
        let idle = contacts.values().filter(|one| lock(&one.idle).is_some());
        self.room.available_permits() + idle.count()
    }

    /// Like `room`, for a message that waited for a sign-in. The user is done with that sign-in,
    /// so this can also take its place, but never while a method runs.
    pub async fn room_after_sign_in(&self, agent: &str) -> Option<OwnedSemaphorePermit> {
        if let Some(place) = self.room().await {
            return Some(place);
        }
        let ending = lock(&self.claims).get(agent).is_some_and(|claimed| {
            // Locked until the end, so that no method can start in between.
            let resting = lock(&claimed.resting);
            if *resting {
                claimed.closing.cancel();
            }
            claimed.closing.is_cancelled() && !claimed.ended.is_cancelled()
        });
        if ending { self.next_room().await } else { None }
    }

    async fn next_room(&self) -> Option<OwnedSemaphorePermit> {
        let place = Arc::clone(&self.room).acquire_owned();
        tokio::time::timeout(ROOM_TIME, place).await.ok()?.ok()
    }
}

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The first line of the task that has words, at most 80 characters. Otherwise the name of the
/// first image.
fn title(said: &Said) -> Option<String> {
    let mut lines = said.text.lines().map(str::trim);
    let line = lines
        .find(|line| !line.is_empty())
        .or_else(|| said.images.first().map(|image| image.name.as_str()))?;
    Some(short_title(line))
}

/// At most 80 characters. A longer one ends after a whole word, if there is one near the end.
pub fn short_title(line: &str) -> String {
    let Some((end, _)) = line.char_indices().nth(MAX_TITLE) else {
        return line.to_owned();
    };
    // One less, for the dots.
    let end = line[..end]
        .char_indices()
        .next_back()
        .map_or(0, |(at, _)| at);
    let start = &line[..end];
    let is_word_over = line[end..].starts_with(char::is_whitespace);
    let words = match start.rfind(char::is_whitespace) {
        Some(at) if !is_word_over && at >= end / 2 => &start[..at],
        _ => start,
    };
    let words = words.trim_end_matches(|c: char| c.is_whitespace() || ",;:-".contains(c));
    format!("{words}…")
}

/// What the form for a new session shows about a folder.
pub struct FolderState {
    pub git: bool,
    pub branch: Option<String>,
    /// There are changes that are not committed.
    pub dirty: bool,
    /// The name of the project that it belongs to.
    pub project: String,
    /// Where it is on the web, such as `github.com/acme/api`.
    pub origin: Option<String>,
    /// There is a commit, so a copy can be made.
    pub commits: bool,
}

/// An error is for the user to read.
pub async fn folder_state(folder: &str) -> Result<FolderState, String> {
    let folder = check_folder(folder)?;
    let work = async {
        let git = Git::new(Path::new(&folder), git::TIME).await?;
        let Some(place) = git.place().await? else {
            return Ok(None);
        };
        let args = [
            "status",
            "--porcelain",
            "-z",
            // Also against settings that hide new files.
            "--untracked-files=normal",
            "--ignore-submodules=dirty",
        ];
        let dirty = git.says_anything(args).await?;
        let origin = branch::origin(&git).await;
        Ok::<_, git::Problem>(Some((place, dirty, origin)))
    };
    let (place, dirty, origin) = match work.await {
        Ok(Some((place, dirty, origin))) => (Some(place), dirty, origin),
        Ok(None) | Err(git::Problem::Missing) => (None, false, None),
        Err(problem) => return Err(format!("ADE cannot look at this folder: {problem}")),
    };
    let project = project::key(Path::new(&folder)).unwrap_or(folder);
    Ok(FolderState {
        git: place.is_some(),
        commits: place.as_ref().is_some_and(|place| place.head.is_some()),
        branch: place.and_then(|place| place.branch),
        dirty,
        project: project::name(&project),
        origin,
    })
}

/// The key of the project that a folder belongs to. An error is for the user to read.
pub fn project_of(folder: &str) -> Result<String, String> {
    let folder = check_folder(folder)?;
    project::key(Path::new(&folder))
        .ok_or_else(|| "ADE cannot read the path of this folder".to_owned())
}

pub async fn place(folder: &Path) -> Result<Option<Place>, git::Problem> {
    Git::new(folder, git::TIME).await?.place().await
}

/// Reads an SVG file into an address that holds all of it.
fn read_icon(file: &Path) -> Result<String> {
    let mut svg = Vec::new();
    std::fs::File::open(file)?
        .take(MAX_ICON + 1)
        .read_to_end(&mut svg)?;
    icon_address(&svg)
}

pub fn icon_address(svg: &[u8]) -> Result<String> {
    if svg.len() as u64 > MAX_ICON {
        bail!("it is larger than 64 KiB");
    }
    if !svg.windows(4).any(|part| part == b"<svg") {
        bail!("it is not an SVG file");
    }
    let mut address = "data:image/svg+xml,".to_owned();
    for &byte in svg {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            address.push(char::from(byte));
        } else {
            address.push_str(&format!("%{byte:02X}"));
        }
    }
    Ok(address)
}

/// Gives the real path of a folder that an agent may work in.
pub const EDITS_NEED_ASKING: &str = "this agent decides by itself when to ask, so ADE cannot \
                                     allow only its edits";
const EDITS_NEED_A_COPY: &str = "an agent can edit files without asking only in a separate copy";

pub fn check_folder(folder: &str) -> Result<String, String> {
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
        let title = |text: &str| {
            title(&Said {
                text: text.to_owned(),
                ..Said::default()
            })
        };
        assert_eq!(title("\n  Fix it \nnow").as_deref(), Some("Fix it"));
        assert_eq!(title(&"é".repeat(80)), Some("é".repeat(80)));
        assert_eq!(title(&"é".repeat(90)), Some(format!("{}…", "é".repeat(79))));
        let long = "One test fails. Run the tests, find the cause, fix the code, and then run them again please";
        let short =
            "One test fails. Run the tests, find the cause, fix the code, and then run them…";
        assert_eq!(title(long).as_deref(), Some(short));
        let long = format!("{}, and more of it", "word ".repeat(15).trim_end());
        let short = format!("{}, and…", "word ".repeat(15).trim_end());
        assert_eq!(title(&long), Some(short));
        let long = format!("{}, {}", "word ".repeat(15).trim_end(), "b".repeat(20));
        let short = format!("{}…", "word ".repeat(15).trim_end());
        assert_eq!(title(&long), Some(short));
        assert_eq!(title(" \n\t"), None);
    }
}
