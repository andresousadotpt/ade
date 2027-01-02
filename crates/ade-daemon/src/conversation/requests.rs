//! What the agent of a session asks ADE for with its tools: secrets, and commands that use them.
//! `docs/variables.md` is the contract.
//!
//! A request stays open until the user answers, also when the turn ends before. Whoever waits for
//! it in a tool call gets the answer there. When nobody waits any more, the agent gets a message
//! from ADE instead. So no answer of the user is lost.

mod helpers;
mod links;

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::Value;
use tokio::sync::{mpsc, oneshot, watch};
use tokio_util::sync::CancellationToken;

pub(super) use self::helpers::FromLink;
use self::helpers::Handed;
use super::{BUSY, Conversation, End};
use crate::agents::Command;
use crate::connected::{AppCall, Asked, Verdict};
use crate::describe::{shorten, start_of, visible_line, visible_text};
use crate::environment::check_name;
use crate::exposed::{Known, check_command};
use crate::filter::{Filter, is_removed};
use crate::mcp::{
    Answer, Later, ReplyCall, RequestCall, RunCall, SecretCall, Told, ToolCall, What,
};
use crate::model::{
    Allowed, Author, Cautions, Choice, CommandState, Environment, EventBody, Helper, OptionKind,
    Place, ProposalState, Proposed, Queued, RowBody, SavedFor, SecretState, SentCode, Stage,
    Waiting, When,
};
use crate::outside::CodeRef;
use crate::run::{self, Done, Job};
use crate::secret::Secret;
use crate::shown_page::PageCall;
use crate::store::{now_ms, read_body, read_comment, read_output, read_page_times};
use crate::transcript::{MAX_DETAIL, ONLY_ONCE, row_id};
use crate::variables::{Kind, New, Refusal, Stamp, Usable, Use};
use crate::{files, log, project};

/// How many requests of one session can be open, and how many there can be in an hour.
const MAX_OPEN: usize = 3;
const MAX_IN_AN_HOUR: usize = 30;
/// The same for calls of apps.
const MAX_OPEN_CALLS: usize = 8;
const MAX_CALLS_IN_AN_HOUR: usize = 100;
/// Of what an app calls its tool. In letters.
const MAX_TITLE: usize = 200;
const MAX_PAGES_IN_AN_HOUR: usize = 60;
const HOUR: Duration = Duration::from_secs(60 * 60);
/// How long a command may run.
const RUN_TIME: Duration = Duration::from_secs(30 * 60);
const MAX_REASON: usize = 500;
const MAX_COMMAND: usize = 4_000;
const MAX_NAMES: usize = 20;
/// Of what goes to GitHub or GitLab, in characters.
pub const MAX_REQUEST_TITLE: usize = 255;
pub const MAX_PROPOSED: usize = 60_000;
/// How much of the output the agent gets, in characters.
const MAX_OUTPUT: usize = 30_000;
/// What comes before the id in the id of a row.
const COMMAND: &str = "command";

/// The answers to a call of an app.
const ONCE: &str = "once";
const SESSION: &str = "session";
const NO: &str = "no";

const NO_ANSWER: &str = "ADE cannot read the variables. Try again";

/// What the user does with a request for a secret. Nothing in here can be printed.
pub enum SecretAnswer {
    Saved {
        value: Secret,
        all_projects: bool,
        environment: Option<Environment>,
    },
    /// Only for this session.
    Session {
        value: Secret,
        environment: Option<Environment>,
    },
    Declined,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Approval {
    Once,
    /// The same command again, too.
    Session,
    No,
}

/// Why an answer of the user did not count.
#[derive(Debug)]
pub enum NotTaken {
    /// The request is not open any more.
    Closed,
    /// For the user to read.
    Bad(String),
}

pub type Taken = oneshot::Sender<Result<(), NotTaken>>;

type Waiters = Vec<oneshot::Sender<Answer>>;

struct OpenSecret {
    row_id: String,
    name: String,
    environment: Environment,
    waiters: Waiters,
}

/// A command with everything that the user approves.
#[derive(Clone, PartialEq)]
struct Task {
    command: String,
    names: Vec<String>,
    environment: Environment,
    /// Inside the folder of the session.
    folder: PathBuf,
    /// Write the command into this file instead.
    write: Option<PathBuf>,
    /// On this server, in this project there.
    server: Option<(String, Option<String>)>,
    /// The command is a task for another agent.
    helper: Option<Handed>,
}

struct OpenCommand {
    row_id: String,
    task: Task,
    /// More for the card, when it has to do with another server.
    place: Place,
    /// The secrets that the card shows as added in a terminal.
    unseen: Vec<String>,
    waiters: Waiters,
    runs: Arc<watch::Sender<bool>>,
    stop: CancellationToken,
    /// After a yes, this command needs no other one: of this machine, in this project.
    remember: Option<(String, String)>,
    /// A helper that works has a place among those of its session.
    working: Option<crate::helpers::Place>,
}

/// A tool of an account, as the user saw it.
#[derive(Clone, PartialEq)]
struct AppTool {
    account: String,
    tool: String,
    print: String,
    /// Of the rule that asked.
    ruled: String,
}

impl AppTool {
    fn of(call: &AppCall) -> Self {
        Self {
            account: call.account.clone(),
            tool: call.tool.clone(),
            print: call.print.clone(),
            ruled: call.ruled.clone(),
        }
    }
}

struct OpenCall {
    row_id: String,
    call: AppCall,
    /// The name of the tool for the agent.
    name: String,
    /// The row of the tool that waits, if ADE knows it.
    tool: Option<String>,
    waiter: Option<oneshot::Sender<Verdict>>,
}

/// What a command says while it goes on by itself.
pub enum News {
    Ended {
        row_id: String,
        done: Done,
        /// Somebody said no on the other server.
        refused: bool,
        /// Why it could not run to its end.
        problem: Option<String>,
    },
    /// More is known about a helper.
    Helper {
        row_id: String,
        helper: Box<Helper>,
        code: Option<Box<SentCode>>,
    },
    /// It is on another server, and went on there.
    Away {
        row_id: String,
        stage: Stage,
        session: Option<String>,
        code: Option<Box<SentCode>>,
    },
}

impl News {
    fn ended(row_id: String, done: Done) -> Self {
        Self::Ended {
            row_id,
            done,
            refused: false,
            problem: None,
        }
    }
}

pub struct Requests {
    /// The rows of what the agent wrote to send.
    proposals: Vec<String>,
    /// Calls of apps that wait for the user.
    app_calls: Vec<OpenCall>,
    /// Tools of apps that may be called again.
    allowed_tools: Vec<AppTool>,
    /// Calls that the user allowed when nobody waited any more. Each goes through once.
    granted: Vec<AppCall>,
    secrets: Vec<OpenSecret>,
    commands: Vec<OpenCommand>,
    /// Values only for this session. They win over every other one.
    values: HashMap<(String, Option<Environment>), (Arc<Secret>, Stamp)>,
    /// Commands that may run again, for as long as these values stay the same.
    allowed: Vec<(Task, Stamps)>,
    /// When the last requests came.
    times: VecDeque<Instant>,
    /// The same for the calls of apps.
    app_times: VecDeque<Instant>,
    /// The same for pages in the chat, as the time of the clock. Nothing before the first one, because
    /// those from before a restart count as well.
    page_times: Option<VecDeque<i64>>,
    last_stamp: u64,
    tell: mpsc::UnboundedSender<News>,
    pub news: mpsc::UnboundedReceiver<News>,
}

impl Default for Requests {
    fn default() -> Self {
        let (tell, news) = mpsc::unbounded_channel();
        Self {
            proposals: Vec::new(),
            app_calls: Vec::new(),
            allowed_tools: Vec::new(),
            granted: Vec::new(),
            secrets: Vec::new(),
            commands: Vec::new(),
            values: HashMap::new(),
            allowed: Vec::new(),
            times: VecDeque::new(),
            app_times: VecDeque::new(),
            page_times: None,
            last_stamp: 0,
            tell,
            news,
        }
    }
}

impl Requests {
    /// Every command needs a new yes.
    pub fn forget_allowed(&mut self) {
        self.allowed.clear();
        self.allowed_tools.clear();
        self.granted.clear();
    }

    /// Whether this is the card of a call of an app.
    pub fn is_app_call(&self, row_id: &str) -> bool {
        self.app_calls.iter().any(|open| open.row_id == row_id)
    }

    /// Counts a new request. An error is for the agent to read.
    fn count(&mut self) -> Result<(), Answer> {
        // Helpers have a limit of their own.
        let commands = self.commands.iter().filter(|o| o.task.helper.is_none());
        if self.proposals.len() + self.secrets.len() + commands.count() >= MAX_OPEN {
            return Err(Answer::error(format!(
                "{MAX_OPEN} requests of this session are open already. Wait until one is done"
            )));
        }
        self.count_time()
    }

    /// The same for what can go on beside other requests.
    fn count_time(&mut self) -> Result<(), Answer> {
        self.times.retain(|time| time.elapsed() < HOUR);
        if self.times.len() >= MAX_IN_AN_HOUR {
            return Err(Answer::error(format!(
                "This session has asked {MAX_IN_AN_HOUR} times in the last hour. That is the \
                 limit, so try again later"
            )));
        }
        self.times.push_back(Instant::now());
        Ok(())
    }
}

/// The values for a command, and what they are worth later.
#[derive(Default)]
struct Values {
    plain: Vec<(String, Arc<Secret>)>,
    secrets: Vec<(String, Arc<Secret>)>,
    stamps: Stamps,
    cautions: Cautions,
    /// A plain one was added in a terminal, and nobody has looked at it yet.
    has_unseen: bool,
}

/// Which values a command had. Plain ones count too, because they can change what it does.
#[derive(Clone, Default, PartialEq)]
struct Stamps {
    secrets: Vec<Stamp>,
    plain: Vec<(String, Stamp)>,
}

fn now(answer: Answer) -> Told {
    Told::Now(answer)
}

fn wrong(text: impl Into<String>) -> Told {
    Told::Now(Answer::error(text))
}

fn later(waiters: &mut Waiters, what: What) -> Told {
    let (waiter, news) = oneshot::channel();
    // Those who have gone do not wait any more.
    waiters.retain(|waiter| !waiter.is_closed());
    waiters.push(waiter);
    Told::Later(Later { news, what })
}

impl OpenCommand {
    /// The user has nothing to say about it any more.
    fn goes(&self) -> bool {
        self.task.server.is_some() || self.working.is_some() || *self.runs.borrow()
    }

    fn wait(&mut self) -> Told {
        let id = shown_id(&self.row_id).to_owned();
        let what = match self.working {
            Some(_) => What::Helper(id),
            None => What::Command {
                id,
                runs: Arc::clone(&self.runs),
            },
        };
        later(&mut self.waiters, what)
    }
}

/// The id of a command as the agent knows it.
pub fn shown_id(row_id: &str) -> &str {
    row_id
        .strip_prefix(COMMAND)
        .and_then(|id| id.strip_prefix('-'))
        .unwrap_or(row_id)
}

/// What the agent hears when nobody waited for the yes of the user.
fn allowed(name: &str) -> String {
    format!("The user allowed {name}. Call it again with the same arguments")
}

fn is_available(name: &str) -> String {
    format!("{name} is available")
}

fn has_ended(row_id: &str) -> String {
    let id = shown_id(row_id);
    format!("The command {id} has ended. Call command_result.")
}

const STOPPED: &str = "The user stopped this";
const REFUSED: &str = "The user did not allow this command";
const DELETING: &str = "ADE is deleting the folder of this session";

impl Conversation {
    // ---- Calls of the agent ----

    /// Handles a call of one of ADE's tools.
    pub(super) async fn tool_call(
        &mut self,
        call: ToolCall,
        reply: oneshot::Sender<Told>,
    ) -> Result<(), End> {
        let told = match call {
            ToolCall::List(environment) => now(self.names(environment).await),
            // The turn is on its way to its end, and nothing new may start in it.
            ToolCall::Secret(_)
            | ToolCall::Run(_)
            | ToolCall::ProposeRequest(_)
            | ToolCall::ProposeReply(_)
            | ToolCall::Page(_)
            | ToolCall::Away(_)
            | ToolCall::Helper(_)
                if self.user_stops =>
            {
                wrong("The user stopped the agent, so ADE does nothing. End your turn now")
            }
            ToolCall::Secret(call) => self.ask_for_secret(call).await,
            ToolCall::Run(call) => self.ask_to_run(call).await,
            ToolCall::Result(id) => self.result_of(&id).await?,
            ToolCall::ProposeRequest(call) => now(self.propose_request(call)),
            ToolCall::ProposeReply(call) => now(self.propose_reply(call).await),
            ToolCall::Page(call) => now(self.show_page(call).await),
            ToolCall::Away(call) => self.ask_away(call).await,
            ToolCall::Helper(call) => self.ask_for_helper(call).await,
            ToolCall::Linked(mut call) => match call.helper.take() {
                Some(helper) => self.ask_helper(*call, *helper).await,
                None => self.ask_linked(*call).await,
            },
        };
        // When the caller has gone, the answer of the user becomes a message.
        let _ = reply.send(told);
        self.save();
        Ok(())
    }

    /// Everything that the project of this session can use, with the values only for this session.
    async fn usable(&self, environment: Environment) -> Option<BTreeMap<String, Usable>> {
        let found = self
            .agents
            .variables
            .usable(self.project_key(), environment);
        let mut usable = match found.await {
            Ok(usable) => usable,
            Err(error) => {
                log(format_args!(
                    "{}: cannot read variables: {error:#}",
                    self.id
                ));
                return None;
            }
        };
        let mut own: Vec<_> = self.requests.values.iter().collect();
        // The one for this environment comes last, and wins.
        own.sort_by_key(|((_, for_environment), _)| for_environment.is_some());
        for ((name, for_environment), (value, stamp)) in own {
            if for_environment.is_none_or(|wanted| wanted == environment) {
                let own = Usable {
                    kind: Kind::Secret,
                    rank: (true, true),
                    value: Some(Arc::clone(value)),
                    stamp: stamp.clone(),
                    unseen: false,
                };
                usable.insert(name.clone(), own);
            }
        }
        Some(usable)
    }

    fn project_key(&self) -> Option<String> {
        let sessions = self.agents.store.sessions();
        let sessions = sessions.borrow();
        sessions.get(&self.id)?.project_key.clone()
    }

    async fn names(&self, environment: Environment) -> Answer {
        let Some(usable) = self.usable(environment).await else {
            return Answer::error(NO_ANSWER);
        };
        let list = |title: &str, kind: Kind, can_open: bool| {
            let fits = |usable: &Usable| usable.kind == kind && usable.value.is_some() == can_open;
            let names = usable.iter().filter(|(_, usable)| fits(usable));
            let names: Vec<_> = names.map(|(name, _)| format!("- {name}\n")).collect();
            if names.is_empty() {
                String::new()
            } else {
                format!("{title}\n{}", names.concat())
            }
        };
        let text = [
            list("Secrets, for run_with_secrets:", Kind::Secret, true),
            list(
                "Plain variables, which each command has already:",
                Kind::Plain,
                true,
            ),
            list(
                "Secrets that need a new value. Ask with request_secret:",
                Kind::Secret,
                false,
            ),
        ]
        .concat();
        Answer::ok(if text.is_empty() {
            "This project has no variables yet"
        } else {
            text.trim_end()
        })
    }

    async fn ask_for_secret(&mut self, call: SecretCall) -> Told {
        let SecretCall {
            name,
            reason,
            used_for,
            environment,
        } = call;
        let environment = environment.unwrap_or(Environment::Development);
        if let Err(problem) = check_name(&name) {
            return wrong(problem);
        }
        let plain = |text: &str| shorten(visible_line(text.trim()).into_owned(), MAX_REASON);
        let reason = plain(&reason);
        if reason.is_empty() {
            return wrong("Write a reason for the user");
        }
        let Some(usable) = self.usable(environment).await else {
            return wrong(NO_ANSWER);
        };
        match usable.get(&name) {
            Some(Usable {
                kind: Kind::Plain,
                value: Some(_),
                ..
            }) => {
                return now(Answer::ok(format!(
                    "{name} is a plain variable, so each command has it already. It is in your own \
                     environment after your next start"
                )));
            }
            Some(Usable { value: Some(_), .. }) => {
                let text = is_available(&name);
                self.forget_news(&text);
                return now(Answer::ok(text));
            }
            _ => {}
        }
        let same = |open: &&mut OpenSecret| open.name == name && open.environment == environment;
        if let Some(open) = self.requests.secrets.iter_mut().find(same) {
            return later(&mut open.waiters, What::Secret(name));
        }
        if let Err(answer) = self.requests.count() {
            return now(answer);
        }
        let row_id = row_id("secret");
        let body = EventBody::Secret {
            row_id: row_id.clone(),
            name: name.clone(),
            reason,
            used_for: used_for
                .as_deref()
                .map(plain)
                .filter(|text| !text.is_empty()),
            environment,
            project: self.project_name(),
        };
        self.transcript
            .open_own(row_id.clone(), body, Some(Waiting::Value));
        let mut open = OpenSecret {
            row_id,
            name: name.clone(),
            environment,
            waiters: Vec::new(),
        };
        let told = later(&mut open.waiters, What::Secret(name));
        self.requests.secrets.push(open);
        told
    }

    fn project_name(&self) -> String {
        match self.project_key() {
            Some(key) => project::name(&key),
            None => self
                .agents
                .session(&self.id)
                .map(|session| session.project)
                .unwrap_or_default(),
        }
    }

    async fn ask_to_run(&mut self, call: RunCall) -> Told {
        let task = match self.read_task(call) {
            Ok(task) => task,
            Err(problem) => return wrong(problem),
        };
        // First, because a command that runs already may have changed what it needs.
        let same = |open: &&mut OpenCommand| open.task == task;
        if let Some(open) = self.requests.commands.iter_mut().find(same) {
            return open.wait();
        }
        if let Err(problem) = self.open_folder(&task) {
            return wrong(problem);
        }
        let values = match self.values(&task).await {
            Ok(values) => values,
            Err(problem) => return wrong(problem),
        };
        // Also for one that is refused here, because the answer says something about the values.
        if let Err(answer) = self.requests.count() {
            return now(answer);
        }
        if let Err(problem) = check_command(&self.agents, task.command.clone()).await {
            return wrong(problem);
        }
        let mut allowed = self.requests.allowed.iter();
        let allowed = allowed.any(|(other, stamps)| *other == task && *stamps == values.stamps);
        let allowed = (allowed || self.is_scheduled(&task, &values)) && !self.is_guarded();
        let row_id = row_id(COMMAND);
        let shown = shown_command(&task, &values);
        let cautions = values.cautions.clone();
        let mut open = OpenCommand {
            row_id: row_id.clone(),
            task,
            place: Place::default(),
            unseen: cautions.unseen.clone(),
            waiters: Vec::new(),
            runs: Arc::new(watch::Sender::new(false)),
            stop: self.agents.stop.child_token(),
            remember: None,
            working: None,
        };
        let told = open.wait();
        if allowed && let Err(problem) = self.start(&open, values).await {
            return wrong(problem);
        }
        let body = EventBody::Command {
            row_id: row_id.clone(),
            command: shown,
            names: open.task.names.clone(),
            environment: open.task.environment,
            folder: visible_line(&open.task.folder.to_string_lossy()).into_owned(),
            state: if allowed {
                CommandState::Running
            } else {
                CommandState::Waiting
            },
            cautions,
            place: Box::default(),
        };
        let waits = (!allowed).then_some(Waiting::Command);
        self.transcript.open_own(row_id, body, waits);
        self.requests.commands.push(open);
        told
    }

    /// Whether the user allowed exactly this for a schedule. Otherwise the schedule hears what it
    /// was, because the run ends here.
    fn is_scheduled(&self, task: &Task, values: &Values) -> bool {
        let Some(session) = self.agents.session(&self.id) else {
            return false;
        };
        let Some(run) = session.alone() else {
            return false;
        };
        let top = task.folder.as_os_str().is_empty();
        // An agent can have added a variable in a terminal.
        let is_known = values.cautions.unseen.is_empty() && !values.has_unseen;
        if !top || task.environment != Environment::Development || !is_known {
            return false;
        }
        let wanted = Allowed {
            command: task.command.clone(),
            names: task.names.clone(),
        };
        let may = run.commands.contains(&wanted);
        if !may {
            self.agents.alone.wants(&self.id, wanted);
        }
        may
    }

    /// An error is for the agent to read.
    fn read_task(&self, call: RunCall) -> Result<Task, String> {
        let command = call.shell_command;
        if command.trim().is_empty() {
            return Err("Write a command".to_owned());
        }
        if command.contains('\0') {
            return Err("A command cannot contain a zero character".to_owned());
        }
        if command.chars().count() > MAX_COMMAND {
            return Err(format!(
                "The command is longer than {MAX_COMMAND} characters, which is too much for the \
                 user to read. Write it into a script"
            ));
        }
        let mut names = call.names;
        names.sort_unstable();
        names.dedup();
        if names.is_empty() {
            return Err(
                "Name the secrets that it needs. Run a command without secrets yourself".to_owned(),
            );
        }
        if names.len() > MAX_NAMES {
            return Err(format!("A command can use {MAX_NAMES} secrets"));
        }
        for name in &names {
            check_name(name)?;
        }
        let given = call.folder.unwrap_or_default();
        let inside = self
            .session_folder()
            .and_then(|folder| inside(&folder, &given));
        let folder = inside.ok_or("The folder must be inside the folder of this session")?;
        Ok(Task {
            command,
            names,
            environment: call.environment.unwrap_or(Environment::Development),
            folder,
            write: None,
            server: None,
            helper: None,
        })
    }

    fn session_folder(&self) -> Option<PathBuf> {
        let folder = self.agents.session(&self.id)?.folder?;
        Some(folder.into())
    }

    /// An error is for the user or the agent to read.
    fn open_folder(&self, task: &Task) -> Result<(PathBuf, std::os::fd::OwnedFd), String> {
        let top = self.session_folder().ok_or("This session has no folder")?;
        let open = files::open_inside(&top, &task.folder);
        let open = open.map_err(|error| format!("ADE cannot open the folder: {error}"))?;
        // Without a `/` at the end.
        let path = top.join(&task.folder).components().collect();
        Ok((path, open))
    }

    /// The values that a command needs now. An error is for the user or the agent to read.
    async fn values(&self, task: &Task) -> Result<Values, String> {
        let usable = self.usable(task.environment).await.ok_or(NO_ANSWER)?;
        let mut values = Values::default();
        let mut missing = Vec::new();
        for name in &task.names {
            match usable.get(name) {
                Some(Usable {
                    kind: Kind::Plain, ..
                }) => {
                    return Err(format!(
                        "{name} is a plain variable, which each command has already. Leave it out \
                         of the names"
                    ));
                }
                Some(Usable {
                    value: Some(value),
                    stamp,
                    unseen,
                    ..
                }) => {
                    if *unseen {
                        values.cautions.unseen.push(name.clone());
                    }
                    if !is_removed(value) {
                        values.cautions.short.push(name.clone());
                    }
                    values.secrets.push((name.clone(), Arc::clone(value)));
                    values.stamps.secrets.push(stamp.clone());
                }
                _ => missing.push(name.as_str()),
            }
        }
        if !missing.is_empty() {
            return Err(format!(
                "These secrets are missing: {}. Ask for them with request_secret first",
                missing.join(", ")
            ));
        }
        for (name, usable) in usable {
            if let (Kind::Plain, Some(value)) = (usable.kind, usable.value) {
                values.has_unseen |= usable.unseen;
                values.stamps.plain.push((name.clone(), usable.stamp));
                values.plain.push((name, value));
            }
        }
        Ok(values)
    }

    /// Starts a command that the user approved. An error is for the user or the agent to read.
    async fn start(&self, open: &OpenCommand, values: Values) -> Result<(), String> {
        if open.stop.is_cancelled() {
            return Err("This was stopped, or its link was taken back".to_owned());
        }
        if let Some(file) = &open.task.write {
            return self.write(open, file);
        }
        let (path, folder) = self.open_folder(&open.task)?;
        let in_use = self.agents.in_use.command(&path);
        let in_use = in_use.ok_or(DELETING)?;
        if open.task.names.is_empty() {
            self.run_without_secrets(open, values, folder, path, in_use);
            return Ok(());
        }
        let note = Use {
            at: now_ms(),
            session_id: self.id.clone(),
            agent: self.agent_id(),
            command: shown_command(&open.task, &values),
            names: open.task.names.clone(),
            exit_code: None,
        };
        let ids = values
            .stamps
            .secrets
            .iter()
            .filter_map(|stamp| match stamp {
                Stamp::Saved { id, .. } => Some(id.clone()),
                Stamp::Session(_) => None,
            });
        let agents = Arc::clone(&self.agents);
        let num = agents.variables.used(note, ids.collect()).await;
        let num = num.map_err(|error| {
            log(format_args!(
                "{}: cannot note a command: {error:#}",
                self.id
            ));
            "ADE cannot save that this command runs, so it did not start it"
        })?;
        let job = Job {
            command: open.task.command.clone(),
            folder,
            path,
            plain: values.plain,
            secrets: values.secrets,
            stop: open.stop.clone(),
            time: RUN_TIME,
            in_use,
        };
        let (row_id, tell) = (open.row_id.clone(), self.requests.tell.clone());
        // Tracked, so that the server waits for the command to end.
        self.agents.tasks.spawn(async move {
            let done = run::run(job).await;
            if let Err(error) = agents.variables.use_ended(num, done.exit_code).await {
                log(format_args!("cannot note the end of a command: {error:#}"));
            }
            // Without a listener, the server stops. The next one closes the row.
            let _ = tell.send(News::ended(row_id, done));
        });
        open.runs.send_replace(true);
        Ok(())
    }

    async fn result_of(&mut self, id: &str) -> Result<Told, End> {
        let row_id = format!("{COMMAND}-{}", shown_id(id));
        let open = &mut self.requests.commands;
        if let Some(open) = open.iter_mut().find(|open| open.row_id == row_id) {
            return Ok(open.wait());
        }
        // Its end may still be on the way to the disk.
        while !self.unsaved.is_empty() {
            self.saved().await?;
        }
        let num = self.agents.store.session_num(&self.id).unwrap_or_default();
        let wanted = row_id.clone();
        let read = self.agents.store.read(move |conn| {
            let body = read_body(conn, num, &wanted).ok();
            Ok((body, read_output(conn, num, &wanted)?))
        });
        let (body, output) = match read.await {
            Ok(found) => found,
            Err(error) => {
                log(format_args!("{}: cannot read a result: {error:#}", self.id));
                return Ok(wrong("ADE cannot read this result. Try again"));
            }
        };
        let Some(RowBody::Command {
            state,
            exit_code,
            ms,
            hidden,
            place,
            problem,
            ..
        }) = body
        else {
            return Ok(wrong("This session has no command with this id"));
        };
        self.forget_end(&row_id, &place);
        if place.helper.is_some() {
            let answer = output.unwrap_or_default();
            let answer = helpers::told(&place, state, problem.as_deref(), &answer);
            return Ok(now(answer));
        }
        Ok(now(match state {
            _ if problem.is_some() => Answer::error(problem.unwrap_or_default()),
            CommandState::Done if place.server.is_some() => {
                let output = output.unwrap_or_default();
                let words = result(exit_code, ms.unwrap_or_default(), hidden, &output);
                Answer::ok(links::told(&place, &words))
            }
            CommandState::Done => {
                let output = output.unwrap_or_default();
                Answer::ok(result(exit_code, ms.unwrap_or_default(), hidden, &output))
            }
            CommandState::Refused => Answer::ok(REFUSED),
            _ => Answer::ok(STOPPED),
        }))
    }

    // ---- Answers of the user ----

    pub(super) async fn answer_secret(
        &mut self,
        row_id: &str,
        answer: SecretAnswer,
    ) -> Result<(), NotTaken> {
        let secrets = &self.requests.secrets;
        let position = secrets.iter().position(|open| open.row_id == row_id);
        let position = position.ok_or(NotTaken::Closed)?;
        let (name, asked) = (
            secrets[position].name.clone(),
            secrets[position].environment,
        );
        let check = |value: &Secret, environment: Option<Environment>| {
            value
                .check()
                .map_err(|problem| NotTaken::Bad(problem.into()))?;
            if environment.is_some_and(|environment| environment != asked) {
                let text = "The agent needs this value for the other environment";
                return Err(NotTaken::Bad(text.to_owned()));
            }
            Ok(())
        };
        let (state, saved_for) = match answer {
            SecretAnswer::Saved {
                value,
                all_projects,
                environment,
            } => {
                check(&value, environment)?;
                let place = SavedFor {
                    all_projects,
                    environment,
                };
                self.save_secret(&name, asked, value, place).await?;
                (SecretState::Saved, Some(place))
            }
            SecretAnswer::Session { value, environment } => {
                check(&value, environment)?;
                self.requests.last_stamp += 1;
                let stamp = Stamp::Session(self.requests.last_stamp);
                let place = (name.clone(), environment);
                self.requests.values.insert(place, (Arc::new(value), stamp));
                self.search_for_values();
                (SecretState::Session, None)
            }
            SecretAnswer::Declined => (SecretState::Declined, None),
        };
        let open = self.requests.secrets.remove(position);
        self.end_secret(&open.row_id, state, saved_for);
        let text = if state == SecretState::Declined {
            format!("The user declined {name}")
        } else {
            is_available(&name)
        };
        self.tell_agent(open.waiters, Answer::ok(text.clone()), text);
        self.save();
        Ok(())
    }

    async fn save_secret(
        &self,
        name: &str,
        asked: Environment,
        value: Secret,
        place: SavedFor,
    ) -> Result<(), NotTaken> {
        let bad = |text: String| NotTaken::Bad(text);
        let project = match self.project_key() {
            _ if place.all_projects => None,
            Some(key) => Some(key),
            None => return Err(bad("ADE does not know the project of this session".into())),
        };
        let usable = self.usable(asked).await;
        let usable = usable.ok_or_else(|| bad(NO_ANSWER.to_owned()))?;
        let rank = (project.is_some(), place.environment.is_some());
        if usable.get(name).is_some_and(|other| other.rank > rank) {
            return Err(bad(format!(
                "There is another {name} that wins over this one, for this project or this \
                 environment. Save this one in the same place"
            )));
        }
        let new = New {
            name: name.to_owned(),
            kind: Kind::Secret,
            value,
            project: project.clone(),
            environment: place.environment,
        };
        let known: HashSet<_> = project.into_iter().collect();
        match self.agents.variables.save(vec![new], true, &known).await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(Refusal::Bad(problem))) => Err(bad(problem)),
            Ok(Err(_)) => Err(bad("ADE cannot save this value".to_owned())),
            Err(error) => {
                log(format_args!("{}: cannot save a secret: {error:#}", self.id));
                Err(bad("ADE cannot save this value".to_owned()))
            }
        }
    }

    fn end_secret(&mut self, row_id: &str, state: SecretState, saved_for: Option<SavedFor>) {
        let body = EventBody::SecretEnd {
            row_id: row_id.to_owned(),
            state,
            saved_for,
        };
        self.transcript.end_own(row_id, body);
    }

    pub(super) async fn answer_command(
        &mut self,
        row_id: &str,
        answer: Approval,
    ) -> Result<(), NotTaken> {
        let waits = |open: &OpenCommand| open.row_id == row_id && !open.goes();
        let position = self.requests.commands.iter().position(waits);
        let position = position.ok_or(NotTaken::Closed)?;
        if answer == Approval::No {
            let open = self.requests.commands.remove(position);
            self.end_command(&open.row_id, CommandState::Refused, None, None);
            self.tell_agent(open.waiters, Answer::ok(REFUSED), has_ended(&open.row_id));
        } else if self.requests.commands[position].task.helper.is_some() {
            if self.requests.commands[position].stop.is_cancelled() {
                return Err(NotTaken::Bad(
                    "This was stopped, or its link was taken back".to_owned(),
                ));
            }
            let open = self.requests.commands.remove(position);
            self.begin_for_link(open);
        } else {
            let open = &self.requests.commands[position];
            let values = self.values(&open.task).await.map_err(NotTaken::Bad)?;
            let mut unseen = values.cautions.unseen.iter();
            if let Some(name) = unseen.find(|name| !open.unseen.contains(name)) {
                return Err(NotTaken::Bad(format!(
                    "{name} was added in a terminal after this card. Look at it in Settings, \
                     Environment first"
                )));
            }
            let allowed = (open.task.clone(), values.stamps.clone());
            self.start(open, values).await.map_err(NotTaken::Bad)?;
            if !self.is_guarded() {
                self.remember(open).await;
            }
            if answer == Approval::Session && !allowed.0.names.is_empty() && !self.is_guarded() {
                self.requests.allowed.retain(|(task, _)| *task != allowed.0);
                self.requests.allowed.push(allowed);
            }
            self.transcript.start_own(row_id);
        }
        self.save();
        Ok(())
    }

    // ---- Calls of apps ----

    /// Says whether an app may get a call.
    pub(super) fn app_call(&mut self, asked: Asked, reply: oneshot::Sender<Verdict>) {
        let verdict = self.judge(asked);
        // When the caller has gone, the answer of the user becomes a message.
        let _ = reply.send(verdict);
        self.save();
    }

    fn judge(&mut self, asked: Asked) -> Verdict {
        let no = |words: &str| Verdict::No(words.to_owned());
        // The turn is on its way to its end, and nothing new may start in it.
        if self.user_stops {
            return no("The user stopped the agent, so ADE does nothing. End your turn now");
        }
        let Asked { call, asks, .. } = &asked;
        let name = format!("{}: {}", asked.server, call.tool);
        let mut granted = self.requests.granted.iter();
        if let Some(position) = granted.position(|granted| granted == call) {
            self.requests.granted.remove(position);
            self.forget_news(&allowed(&name));
            return Verdict::Go;
        }
        let guarded = self.is_guarded();
        let tool = AppTool::of(call);
        if !guarded && (!asks || self.requests.allowed_tools.contains(&tool)) {
            return Verdict::Go;
        }
        let mut open = self.requests.app_calls.iter_mut();
        if let Some(open) = open.find(|open| open.call == *call) {
            // Two calls at the same time would do the same thing twice.
            if open
                .waiter
                .as_ref()
                .is_some_and(|waiter| !waiter.is_closed())
            {
                return no("The same call waits for the user already");
            }
            let (waiter, verdict) = oneshot::channel();
            open.waiter = Some(waiter);
            return Verdict::Later(verdict);
        }
        if self.requests.app_calls.len() >= MAX_OPEN_CALLS {
            return Verdict::No(format!(
                "{MAX_OPEN_CALLS} calls of this session wait for the user already. Wait until one \
                 is done"
            ));
        }
        let times = &mut self.requests.app_times;
        times.retain(|time| time.elapsed() < HOUR);
        if times.len() >= MAX_CALLS_IN_AN_HOUR {
            return Verdict::No(format!(
                "This session has asked {MAX_CALLS_IN_AN_HOUR} times for calls of apps in the last \
                 hour. That is the limit, so try again later"
            ));
        }
        times.push_back(Instant::now());
        self.show_app_call(asked, name, guarded)
    }

    /// Opens a card.
    fn show_app_call(&mut self, asked: Asked, name: String, guarded: bool) -> Verdict {
        let Asked {
            call,
            label,
            title,
            place,
            ..
        } = asked;
        let row_id = row_id("ask");
        let tool = self.transcript.app_row(&call.account, &call.tool);
        let mut detail = match &call.arguments {
            Value::Object(given) if given.is_empty() => "No arguments".to_owned(),
            given => serde_json::to_string_pretty(given).unwrap_or_default(),
        };
        // After what counts, and short, so that an app can't put its own words in the place of it.
        if !place.is_empty() {
            detail = format!("{detail}\n\nThe app is at {place}");
        }
        if !title.is_empty() && title != call.tool {
            let title = shorten(visible_line(&title).into_owned(), MAX_TITLE);
            detail = format!("{detail}\n\nThe app calls this: {title}");
        }
        let detail = visible_text(&detail).into_owned();
        let choice = |id: &str, name: &str, kind| Choice {
            id: id.to_owned(),
            name: name.to_owned(),
            kind,
        };
        let mut options = vec![choice(ONCE, "Allow once", OptionKind::AllowOnce)];
        if !guarded {
            options.push(choice(
                SESSION,
                "Allow in this session",
                OptionKind::AllowSession,
            ));
        }
        options.push(choice(NO, "Refuse", OptionKind::RejectOnce));
        let body = EventBody::Ask {
            row_id: row_id.clone(),
            title: visible_line(&format!("Use {} of {label}", call.tool)).into_owned(),
            detail: start_of(&detail, MAX_DETAIL).to_owned(),
            detail_bytes: detail.len() as i64,
            options,
            tool: tool.clone(),
        };
        self.transcript
            .open_own(row_id.clone(), body, Some(Waiting::Approval));
        self.transcript.full_detail(row_id.clone(), detail);
        let (waiter, verdict) = oneshot::channel();
        self.requests.app_calls.push(OpenCall {
            row_id,
            call,
            name,
            tool,
            waiter: Some(waiter),
        });
        Verdict::Later(verdict)
    }

    /// An error is for the user to read.
    pub(super) fn answer_app_call(
        &mut self,
        row_id: &str,
        option: &str,
    ) -> Result<(), &'static str> {
        if ![ONCE, SESSION, NO].contains(&option) {
            return Err("ADE did not offer this answer");
        }
        // It was offered before there was such a text.
        if option == SESSION && self.is_guarded() {
            return Err(ONLY_ONCE);
        }
        let calls = &mut self.requests.app_calls;
        let position = calls.iter().position(|open| open.row_id == row_id);
        let open = calls.remove(position.ok_or("This approval is no longer open")?);
        self.end_app_call(row_id, Some(option.to_owned()));
        if let Some(tool) = &open.tool {
            self.transcript.goes_on(tool);
        }
        if option == SESSION {
            let tool = AppTool::of(&open.call);
            if !self.requests.allowed_tools.contains(&tool) {
                self.requests.allowed_tools.push(tool);
            }
        }
        let verdict = || match option {
            NO => Verdict::No(format!("The user did not allow {}", open.name)),
            _ => Verdict::Go,
        };
        let heard = open
            .waiter
            .is_some_and(|waiter| waiter.send(verdict()).is_ok());
        if !heard {
            if option == ONCE {
                self.requests.granted.push(open.call);
            }
            let news = match verdict() {
                Verdict::No(words) => words,
                _ => allowed(&open.name),
            };
            self.tell_agent(Vec::new(), Answer::ok(""), news);
        }
        self.save();
        Ok(())
    }

    fn end_app_call(&mut self, row_id: &str, answer: Option<String>) {
        let body = EventBody::AskEnd {
            row_id: row_id.to_owned(),
            answer,
        };
        self.transcript.end_own(row_id, body);
    }

    // ---- Pages in the chat ----

    async fn show_page(&mut self, call: PageCall) -> Answer {
        let page = match call.read() {
            Ok(page) => page,
            Err(problem) => return Answer::error(problem),
        };
        let since = now_ms() - HOUR.as_millis() as i64;
        if self.requests.page_times.is_none() {
            let num = self.agents.store.session_num(&self.id).unwrap_or_default();
            let store = &self.agents.store;
            let read = store.read(move |conn| read_page_times(conn, num, since));
            match read.await {
                Ok(times) => self.requests.page_times = Some(times.into()),
                Err(error) => {
                    log(format_args!(
                        "{}: cannot count its pages: {error:#}",
                        self.id
                    ));
                    return Answer::error("ADE is busy. Try again");
                }
            }
        }
        let times = self.requests.page_times.get_or_insert_default();
        times.retain(|time| *time > since);
        if times.len() >= MAX_PAGES_IN_AN_HOUR {
            return Answer::error(format!(
                "This session has shown {MAX_PAGES_IN_AN_HOUR} pages in the last hour. That is the \
                 limit"
            ));
        }
        times.push_back(now_ms());
        self.transcript.show_page(page);
        Answer::ok("The page is in the chat now. Do not describe all of it again in your answer")
    }

    // ---- What the agent wants to send ----

    fn propose_request(&mut self, call: RequestCall) -> Answer {
        let title = visible_line(call.title.trim()).into_owned();
        if title.is_empty() || title.chars().count() > MAX_REQUEST_TITLE {
            return Answer::error(format!(
                "Write a title with at most {MAX_REQUEST_TITLE} characters"
            ));
        }
        self.propose(Proposed::Request, title, &call.text, None)
    }

    async fn propose_reply(&mut self, call: ReplyCall) -> Answer {
        let about = match &call.comment_id {
            Some(id) => {
                let (num, wanted) = (self.agents.store.session_num(&self.id), id.clone());
                let found = self
                    .agents
                    .store
                    .read(move |conn| num.map_or(Ok(None), |num| read_comment(conn, num, &wanted)));
                found.await.ok().flatten()
            }
            None => {
                let session = self.agents.session(&self.id);
                let last = session.and_then(|mut session| session.items.pop());
                last.map(|item| (String::new(), item))
            }
        };
        match about {
            Some((to, item)) => {
                let about = Some((to, call.comment_id, item));
                self.propose(Proposed::Reply, String::new(), &call.text, about)
            }
            None if call.comment_id.is_some() => {
                Answer::error("This session has no comment with this id")
            }
            None => Answer::error("This session belongs to no issue and no request"),
        }
    }

    /// Opens a card. The agent doesn't hear what becomes of it: an answer from there would be text
    /// that somebody else wrote.
    fn propose(
        &mut self,
        what: Proposed,
        title: String,
        text: &str,
        about: Option<(String, Option<String>, CodeRef)>,
    ) -> Answer {
        let text = visible_text(text.trim()).into_owned();
        if text.chars().count() > MAX_PROPOSED || (what == Proposed::Reply && text.is_empty()) {
            return Answer::error(format!(
                "Write a text with at most {MAX_PROPOSED} characters"
            ));
        }
        if let Err(answer) = self.requests.count() {
            return answer;
        }
        let row_id = row_id("proposal");
        let (to, comment_id, item) = match about {
            Some((to, id, item)) => (to, id, Some(item)),
            None => (String::new(), None, None),
        };
        let body = EventBody::Proposal {
            row_id: row_id.clone(),
            what,
            title,
            text,
            to,
            comment_id,
            item,
        };
        self.transcript
            .open_own(row_id.clone(), body, Some(Waiting::Proposal));
        self.requests.proposals.push(row_id);
        Answer::ok(
            "ADE shows it to the user, who sends it or not. You will not hear which. Do not send \
             it yourself",
        )
    }

    pub(super) fn answer_proposal(
        &mut self,
        row_id: &str,
        state: ProposalState,
        url: Option<String>,
    ) -> Result<(), NotTaken> {
        let proposals = &mut self.requests.proposals;
        let position = proposals.iter().position(|open| open == row_id);
        proposals.remove(position.ok_or(NotTaken::Closed)?);
        self.end_proposal(row_id, state, url);
        self.save();
        Ok(())
    }

    fn end_proposal(&mut self, row_id: &str, state: ProposalState, url: Option<String>) {
        let body = EventBody::ProposalEnd {
            row_id: row_id.to_owned(),
            state,
            url,
        };
        self.transcript.end_own(row_id, body);
    }

    fn end_command(
        &mut self,
        row_id: &str,
        state: CommandState,
        done: Option<&Done>,
        problem: Option<String>,
    ) {
        let body = EventBody::CommandEnd {
            row_id: row_id.to_owned(),
            state,
            exit_code: done.and_then(|done| done.exit_code),
            ms: done.and_then(|done| done.ms),
            hidden: done.map_or(0, |done| done.hidden),
            problem,
        };
        self.transcript.end_own(row_id, body);
    }

    /// A command went on, or has ended: by itself, or because it had to.
    pub(super) fn hear(&mut self, news: News) {
        let (row_id, done, refused, problem) = match news {
            News::Ended {
                row_id,
                done,
                refused,
                problem,
            } => (row_id, done, refused, problem),
            News::Away {
                row_id,
                stage,
                session,
                code,
            } => return self.went_on(row_id, stage, session, code),
            News::Helper {
                row_id,
                helper,
                code,
            } => return self.learned(row_id, helper, code),
        };
        let commands = &mut self.requests.commands;
        let Some(position) = commands.iter().position(|open| open.row_id == row_id) else {
            return;
        };
        let open = commands.remove(position);
        let state = match () {
            () if refused => CommandState::Refused,
            () if done.stopped || problem.is_some() => CommandState::Cancelled,
            () => CommandState::Done,
        };
        self.end_command(&row_id, state, Some(&done), problem.clone());
        self.transcript.output(row_id.clone(), done.output.clone());
        // After a stop, those who waited know it already.
        if let Some(helper) = open.place.helper.as_ref()
            && !open.stop.is_cancelled()
        {
            let answer = helpers::told(&open.place, state, problem.as_deref(), &done.output);
            let news = helpers::ended(&row_id, helper);
            self.tell_agent(open.waiters, answer, news);
        } else if !open.stop.is_cancelled() {
            let text = result(
                done.exit_code,
                done.ms.unwrap_or_default(),
                done.hidden,
                &done.output,
            );
            let answer = match (problem, &open.task.server) {
                (Some(problem), _) => Answer::error(problem),
                (None, _) if refused => Answer::ok(REFUSED),
                (None, _) if done.stopped => Answer::ok(STOPPED),
                (None, Some(_)) => Answer::ok(links::told(&open.place, &text)),
                (None, None) => Answer::ok(text),
            };
            self.tell_agent(open.waiters, answer, has_ended(&row_id));
        }
        self.save();
    }

    // ---- The end of requests ----

    /// Gives up everything that is open, and what was allowed for later. A command that runs gets
    /// its last row when it has ended.
    pub(super) fn cancel_requests(&mut self) {
        let told = |waiters: Waiters| {
            for waiter in waiters {
                let _ = waiter.send(Answer::ok(STOPPED));
            }
        };
        self.requests.forget_allowed();
        // These came before the stop.
        while let Ok(call) = self.calls.try_recv() {
            match call {
                Command::Tool { reply, .. } => {
                    let _ = reply.send(now(Answer::ok(STOPPED)));
                }
                Command::App { reply, .. } => {
                    let _ = reply.send(Verdict::No(STOPPED.to_owned()));
                }
                _ => {}
            }
        }
        for open in std::mem::take(&mut self.requests.app_calls) {
            self.end_app_call(&open.row_id, None);
            if let Some(waiter) = open.waiter {
                let _ = waiter.send(Verdict::No(STOPPED.to_owned()));
            }
        }
        for row_id in std::mem::take(&mut self.requests.proposals) {
            self.end_proposal(&row_id, ProposalState::Cancelled, None);
        }
        for open in std::mem::take(&mut self.requests.secrets) {
            self.end_secret(&open.row_id, SecretState::Cancelled, None);
            told(open.waiters);
        }
        for mut open in std::mem::take(&mut self.requests.commands) {
            told(std::mem::take(&mut open.waiters));
            if open.goes() {
                open.stop.cancel();
                self.requests.commands.push(open);
            } else {
                self.end_command(&open.row_id, CommandState::Cancelled, None, None);
            }
        }
    }

    /// The changes of this session are searched for these values, too.
    fn search_for_values(&self) {
        self.agents.looks.keep_values(&self.id, self.own_values());
        self.look.notify_one();
    }

    /// The values that are only for this session.
    fn own_values(&self) -> Vec<Known> {
        let values = self.requests.values.iter();
        let known = values.map(|((name, _), (value, stamp))| Known {
            name: name.clone(),
            value: Arc::clone(value),
            stamp: stamp.clone(),
            unseen: false,
        });
        known.collect()
    }

    /// Ends everything that belongs to this session only. An error is for the user to read.
    pub(super) async fn settle(&mut self) -> Result<(), String> {
        if self.transcript.has_open_asks() || !self.queue.messages.is_empty() {
            return Err(BUSY.to_owned());
        }
        self.cancel_requests();
        self.end_commands().await;
        self.requests.values.clear();
        self.search_for_values();
        self.transcript.end_wait();
        self.save_now().await
    }

    /// A command or a helper runs for the agent, or waits for the user.
    pub(super) fn has_commands(&self) -> bool {
        !self.requests.commands.is_empty()
    }

    /// Waits for the end of the commands that got a stop.
    pub(super) async fn end_commands(&mut self) {
        while !self.requests.commands.is_empty() {
            match self.requests.news.recv().await {
                Some(news) => self.hear(news),
                None => break,
            }
        }
    }

    // ---- Messages from ADE ----

    /// Answers the calls that wait. If there is none, the agent gets `news` as a message.
    fn tell_agent(&mut self, waiters: Waiters, answer: Answer, news: String) {
        let mut heard = false;
        for waiter in waiters {
            heard |= waiter.send(answer.clone()).is_ok();
        }
        // Nobody reads the messages of a session that another server uses.
        if heard || self.is_linked() || self.queue.messages.iter().any(|m| is_news(m, &news)) {
            return;
        }
        self.queue.messages.push(Queued {
            id: crate::random_id(),
            text: news,
            images: Vec::new(),
            files: Vec::new(),
            named: Vec::new(),
            comments: Vec::new(),
            when: When::NextStep,
            from: Some(Author::Ade),
            outside: None,
        });
        // Nothing starts by itself after a turn that went wrong.
        self.queue.paused |= self.halted;
        self.queue_changed = true;
    }

    /// The agent has just found this out, so it needs no message.
    fn forget_news(&mut self, news: &str) {
        let found = self.queue.messages.iter().find(|m| is_news(m, news));
        if let Some(id) = found.map(|message| message.id.clone())
            && !self.is_steering(&id)
        {
            self.take_out(&id);
        }
    }
}

fn is_news(message: &Queued, news: &str) -> bool {
    message.from == Some(Author::Ade) && message.text == news
}

/// The command as people see it, without the values, should it contain one.
fn shown_command(task: &Task, values: &Values) -> String {
    let secrets = values.secrets.iter();
    let mut filter = Filter::new(secrets.map(|(name, value)| (name.as_str(), &**value)));
    visible_text(&filter.clean(&task.command)).into_owned()
}

/// The path inside the folder of a session that an agent means.
fn inside(top: &Path, given: &str) -> Option<PathBuf> {
    let path = Path::new(given);
    let path = if path.is_absolute() {
        path.strip_prefix(top).ok()?
    } else {
        path
    };
    // Without each `.` and each double `/`.
    let path: PathBuf = (path.components())
        .filter(|part| !matches!(part, std::path::Component::CurDir))
        .collect();
    files::relative(path.to_str()?)
}

/// What the agent reads about a command that has ended.
fn result(exit_code: Option<i32>, ms: u64, hidden: usize, output: &str) -> String {
    let mut text = match exit_code {
        Some(code) => format!("The command ended with exit code {code}"),
        None => "The command ended without an exit code".to_owned(),
    };
    let seconds = Duration::from_millis(ms).as_secs_f64();
    text.push_str(&format!(" after {seconds:.1} s."));
    match hidden {
        0 => {}
        1 => text.push_str(" 1 value was hidden in the output."),
        count => text.push_str(&format!(" {count} values were hidden in the output.")),
    }
    if output.trim().is_empty() {
        text.push_str(" It printed nothing.");
        return text;
    }
    let end = end_of(output);
    if end.len() < output.len() {
        text.push_str(&format!(
            " These are the last {MAX_OUTPUT} characters of its output."
        ));
    }
    text.push_str("\n\n");
    text.push_str(end);
    text
}

/// As much of a text as an agent gets.
fn end_of(text: &str) -> &str {
    let start = text.char_indices().rev().nth(MAX_OUTPUT - 1);
    &text[start.map_or(0, |(start, _)| start)..]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_should_stay_inside_the_session() {
        let inside = |given: &str| inside(Path::new("/p/acme-api"), given);
        for (given, expected) in [
            ("", ""),
            (".", ""),
            ("./web//src/", "web/src"),
            ("/p/acme-api", ""),
            ("/p/acme-api/web", "web"),
        ] {
            assert_eq!(inside(given), Some(expected.into()), "{given}");
        }
        for bad in [
            "..",
            "web/../..",
            "/p",
            "/p/acme-api2",
            "/",
            ".git/hooks",
            "a\0b",
        ] {
            assert_eq!(inside(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_result_should_end_with_the_end_of_the_output() {
        let short = result(Some(0), 1_234, 1, "done\n");
        assert_eq!(
            short,
            "The command ended with exit code 0 after 1.2 s. 1 value was hidden in the output.\
             \n\ndone\n"
        );
        let long = result(None, 0, 0, &format!("start{}", "é".repeat(MAX_OUTPUT)));
        assert!(!long.contains("start") && long.ends_with(&"é".repeat(MAX_OUTPUT)));
        assert!(result(Some(1), 0, 0, "\n").ends_with("It printed nothing."));
    }
}
