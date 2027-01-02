//! Signing in to an agent, for one app. It works the same for every agent, because it uses only
//! what ACP defines.
//!
//! A sign-in has a process of its own, apart from every session. One task looks after it, and
//! ends everything that it started, also when the app goes away.
//!
//! Nothing here goes to the logs: links, codes and the names of accounts are private.

use std::os::unix::fs::DirBuilderExt;
use std::path::PathBuf;
use std::sync::{Arc, Weak};
use std::time::Duration;

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::value::RawValue;
use serde_json::{Value, json};
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;

use crate::acp::{self, Broken, Elicitation, Message, RpcError};
use crate::agents::{Agents, Claim, FULL};
use crate::environment;
use crate::last_use::How;
use crate::methods::{Kind, Method, SignedIn, Status, check_link, label, paragraph, read_methods};
use crate::process::{Errors, Process, Program};
use crate::term::{self, Ended, Screen};
use crate::ws::{Task, Terminals, ToApp};

/// How long the agent may take to start, and to sign out.
const SETUP_TIME: Duration = Duration::from_secs(60);
/// How long the agent may take to say whether it is signed in. It is only a help.
const STATUS_TIME: Duration = Duration::from_secs(10);
/// How long a method may go on after its link was declined.
const DECLINED_TIME: Duration = Duration::from_secs(10);
/// How long the end of a terminal may take to reach the app.
const TERMINAL_TIME: Duration = Duration::from_secs(2);
const SEND_TIME: Duration = Duration::from_secs(1);
const MAX_ERROR: usize = 500;

/// What the app asks of an open sign-in. Closing it cancels `Claim::closing` instead.
pub enum Command {
    Start {
        method_id: String,
        terminal: Option<Place>,
    },
    Link {
        link_id: String,
        accept: bool,
    },
    SignOut,
    Cancel,
}

/// The terminal that the app has made for a method.
pub struct Place {
    pub term_id: u32,
    pub cols: u16,
    pub rows: u16,
}

/// `SignIn` in the contract.
#[derive(Serialize)]
#[serde(
    tag = "step",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum State {
    Starting,
    Choose {
        status: Status,
        accounts: Vec<String>,
        methods: Vec<Method>,
        can_sign_out: bool,
        error: Option<String>,
    },
    Working {
        method_id: String,
        link: Option<Link>,
    },
    Done,
    Closed {
        error: Option<String>,
    },
}

#[derive(Clone, Serialize)]
pub struct Link {
    id: String,
    url: String,
    message: String,
}

/// A link that the app shows.
struct Shown {
    link: Link,
    elicitation: String,
    /// The agent waits for the answer to this request.
    request: Option<Box<RawValue>>,
}

/// The terminal of the method that runs.
struct Running {
    term_id: u32,
    screen: Arc<Screen>,
    ended: watch::Receiver<Ended>,
    /// An update leaves the files of this one while it runs.
    _program: Option<Arc<Program>>,
}

/// Why an answer of the agent did not come.
enum Trouble {
    /// The app closed the sign-in or has gone, or the server stops.
    Closing,
    Broken(Broken),
    Refused(RpcError),
    TimeIsUp,
}

impl From<Broken> for Trouble {
    fn from(broken: Broken) -> Self {
        Self::Broken(broken)
    }
}

enum Next {
    Message(Box<Message>),
    Command(Command),
    Terminal(Ended),
    TimeIsUp,
}

/// How a method ended, if the sign-in stays open.
enum Outcome {
    Success,
    /// Back to the choice, with a reason unless the user cancelled it.
    Failed(Option<String>),
}

/// How a sign-in ended.
enum End {
    Done,
    Closed(Option<String>),
}

/// An empty folder, only for this user. It goes away with everything in it.
struct Folder(PathBuf);

impl Folder {
    fn new() -> std::io::Result<Self> {
        let path = std::env::temp_dir().join(format!("ade-sign-in-{}", crate::random_id()));
        std::fs::DirBuilder::new().mode(0o700).create(&path)?;
        Ok(Self(path))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // What cannot be removed stays in the system's folder for temporary files.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub struct SignIn {
    agents: Arc<Agents>,
    claim: Claim,
    commands: mpsc::Receiver<Command>,
    to_app: mpsc::Sender<Task>,
    /// Weak, so that the terminals end with their socket.
    terminals: Weak<Terminals>,
    process: Option<Process>,
    last_id: i64,
    methods: Vec<Method>,
    has_status: bool,
    can_sign_out: bool,
    signed_in: SignedIn,
    running: Option<Running>,
}

impl SignIn {
    pub fn new(
        agents: Arc<Agents>,
        claim: Claim,
        commands: mpsc::Receiver<Command>,
        to_app: mpsc::Sender<Task>,
        terminals: Weak<Terminals>,
    ) -> Self {
        Self {
            agents,
            claim,
            commands,
            to_app,
            terminals,
            process: None,
            last_id: 0,
            methods: Vec::new(),
            has_status: false,
            can_sign_out: false,
            signed_in: SignedIn::default(),
            running: None,
        }
    }

    pub async fn run(mut self) {
        // The app may have closed a sign-in for this agent just now.
        self.claim.previous_ended().await;
        let end = match Folder::new() {
            Ok(folder) => {
                let end = match self.serve(&folder).await {
                    Ok(()) => End::Done,
                    Err(end) => end,
                };
                // From here on, the app may open the next one. It waits until this one has ended.
                self.claim.closing.cancel();
                self.end_everything().await;
                end
            }
            Err(error) => End::Closed(Some(format!("ADE cannot make a folder: {error}"))),
        };
        self.claim.closing.cancel();
        self.show(match end {
            End::Done => {
                self.agents.release(&self.claim.agent);
                self.note(How::SignedIn);
                State::Done
            }
            End::Closed(error) => State::Closed { error },
        })
        .await;
    }

    /// Runs methods until one succeeds.
    async fn serve(&mut self, folder: &Folder) -> Result<(), End> {
        let mut error = None;
        loop {
            if self.process.is_none() {
                self.show(State::Starting).await;
                self.connect(folder).await?;
            }
            self.read_status().await?;
            let (method, place) = self.choose(error).await?;
            let ended = match (method.kind, place) {
                (Kind::Terminal, Some(place)) => {
                    self.run_in_terminal(&method, &place, folder).await
                }
                _ => self.run_in_agent(&method).await,
            };
            match ended.map_err(|trouble| self.closed(trouble))? {
                Outcome::Success => return Ok(()),
                Outcome::Failed(reason) => error = reason,
            }
        }
    }

    async fn connect(&mut self, folder: &Folder) -> Result<(), End> {
        let failed = |text: String| End::Closed(Some(text));
        let agents = Arc::clone(&self.agents);
        let program = agents
            .program(&self.claim.agent)
            .ok_or_else(|| failed("This server does not have this agent".to_owned()))?;
        let room = agents.room().await.ok_or_else(|| failed(FULL.to_owned()))?;
        // Its errors can have links and names in them, so nobody sees them.
        let process = Process::start(&program, &folder.0, &[], room, Errors::Hide)
            .map_err(|error| failed(format!("{} cannot start: {error}", program.name)))?;
        self.process = Some(process);

        let params = acp::initialize(&json!({
            "auth": { "terminal": true },
            "elicitation": { "url": {} },
        }));
        let started: acp::Initialized = self
            .call("initialize", params, SETUP_TIME)
            .await
            .map_err(|trouble| self.closed(trouble))?;
        if started.protocol_version != 1 {
            let text = "This agent speaks another version of the protocol";
            return Err(failed(text.to_owned()));
        }
        let auth = started.agent_capabilities.auth.unwrap_or_default();
        self.has_status = auth.status.is_some();
        self.can_sign_out = auth.logout.is_some();
        self.methods = started
            .auth_methods
            .map(|methods| read_methods(methods.get(), &program))
            .unwrap_or_default();
        Ok(())
    }

    /// Asks whether the agent is signed in. Without an answer, that is unknown.
    async fn read_status(&mut self) -> Result<(), End> {
        self.signed_in = SignedIn::default();
        if !self.has_status || self.process.is_none() {
            return Ok(());
        }
        match self
            .call::<Box<RawValue>>("auth/status", json!({}), STATUS_TIME)
            .await
        {
            Ok(answer) => {
                self.signed_in = crate::methods::read_status(answer.get()).unwrap_or_default();
                self.note_status();
            }
            Err(Trouble::Closing) => return Err(End::Closed(None)),
            // It does not work, so do not wait for it again.
            Err(Trouble::TimeIsUp) => self.has_status = false,
            Err(Trouble::Refused(_)) => {}
            Err(trouble @ Trouble::Broken(_)) => return Err(self.closed(trouble)),
        }
        Ok(())
    }

    /// What the agent itself says counts more than how its last turn went.
    fn note_status(&self) {
        match self.signed_in.status {
            Status::SignedIn => self.note(How::SignedIn),
            Status::SignedOut => self.note(How::SignedOut),
            Status::NotNeeded | Status::Unknown => {}
        }
    }

    fn note(&self, how: How) {
        self.agents.last_uses.note(&self.claim.agent, how);
    }

    // ---- Choosing ----

    /// Waits until the user starts a method that may run.
    async fn choose(&mut self, error: Option<String>) -> Result<(Method, Option<Place>), End> {
        let mut error = error;
        let until = Instant::now() + self.agents.sign_in_time;
        self.show_choice(error.clone()).await;
        loop {
            self.claim.rest();
            let next = self.next(until).await;
            if !self.claim.wake() {
                return Err(End::Closed(None));
            }
            match next.map_err(|trouble| self.closed(trouble))? {
                Next::Command(Command::Start {
                    method_id,
                    terminal,
                }) => {
                    let term_id = terminal.as_ref().map(|place| place.term_id);
                    match self.check(&method_id, terminal.as_ref()) {
                        Ok(method) => return Ok((method, terminal)),
                        Err(problem) => self.refuse(problem, term_id).await,
                    }
                }
                Next::Command(Command::SignOut) if self.can_sign_out => {
                    error = self.sign_out().await?;
                    self.show_choice(error.clone()).await;
                }
                Next::Command(Command::SignOut) => {
                    let text = "This agent cannot sign out through ADE";
                    self.refuse(text.to_owned(), None).await;
                }
                // Nothing runs, but the app waits for an answer.
                Next::Command(Command::Cancel) => self.show_choice(error.clone()).await,
                Next::Message(message) => {
                    if self.follow(*message).map_err(|t| self.closed(t))? {
                        self.show_choice(error.clone()).await;
                    }
                }
                Next::Command(Command::Link { .. }) | Next::Terminal(_) => {}
                Next::TimeIsUp => {
                    let text = "ADE closed this, because nobody used it for a while";
                    return Err(End::Closed(Some(text.to_owned())));
                }
            }
        }
    }

    fn check(&self, id: &str, place: Option<&Place>) -> Result<Method, String> {
        let method = self
            .methods
            .iter()
            .find(|method| method.id == id)
            .ok_or("The agent does not offer this way to sign in")?;
        if let Some(reason) = &method.refused {
            return Err(reason.clone());
        }
        match (method.kind, place) {
            (Kind::Terminal, None) => Err("This way to sign in needs a terminal".to_owned()),
            (Kind::Agent, Some(_)) => Err("This way to sign in has no terminal".to_owned()),
            _ => Ok(method.clone()),
        }
    }

    /// Gives the reason if it did not work.
    async fn sign_out(&mut self) -> Result<Option<String>, End> {
        match self.call::<Value>("logout", json!({}), SETUP_TIME).await {
            Ok(_) => {}
            Err(Trouble::Refused(problem)) => return Ok(Some(self.reported(&problem))),
            Err(trouble) => return Err(self.closed(trouble)),
        }
        self.agents.release(&self.claim.agent);
        self.note(How::SignedOut);
        self.read_status().await?;
        Ok(None)
    }

    // ---- Methods ----

    async fn run_in_agent(&mut self, method: &Method) -> Result<Outcome, Trouble> {
        let mut link: Option<Shown> = None;
        let mut declined = None;
        let mut until = Instant::now() + self.agents.sign_in_time;
        self.show_work(method, None).await;
        let id = self.request("authenticate", json!({ "methodId": method.id }))?;
        let failed = loop {
            let message = match self.next(until).await {
                Ok(Next::Message(message)) => *message,
                Ok(Next::Command(Command::Link { link_id, accept })) => {
                    if let Some(shown) = &mut link
                        && shown.link.id == link_id
                        && let Some(request) = shown.request.take()
                    {
                        self.answer_link(&request, if accept { "accept" } else { "decline" })?;
                        if !accept {
                            link = None;
                        }
                        // An accepted link stays: its message can have a code to type there.
                        self.show_work(method, link.as_ref()).await;
                    }
                    continue;
                }
                Ok(Next::Command(Command::Cancel)) => break None,
                Ok(Next::Command(command)) => {
                    self.refuse_second(&command).await;
                    continue;
                }
                Ok(Next::Terminal(_)) => continue,
                Ok(Next::TimeIsUp) => break Some(declined.unwrap_or_else(|| self.too_long())),
                Err(Trouble::Closing) => return Err(Trouble::Closing),
                Err(trouble) => break Some(declined.unwrap_or_else(|| self.explain(&trouble))),
            };
            match message {
                Message::Response { id: other, result } if other == id => {
                    return Ok(match result {
                        Ok(_) => Outcome::Success,
                        Err(problem) => {
                            let reason = declined.unwrap_or_else(|| self.reported(&problem));
                            Outcome::Failed(Some(reason))
                        }
                    });
                }
                Message::Elicitation { id, ask } => match shown_link(ask, id) {
                    Ok(new) => {
                        let old = link.replace(new);
                        if let Some(request) = old.and_then(|old| old.request) {
                            self.answer_link(&request, "cancel")?;
                        }
                        self.show_work(method, link.as_ref()).await;
                    }
                    Err((request, problem)) => {
                        self.answer_link(&request, "decline")?;
                        if let Some(problem) = problem {
                            declined = Some(format!(
                                "ADE did not open the link of {}, because {problem}",
                                self.name()
                            ));
                            // Most agents give up now. Do not let the others keep the user waiting.
                            until = until.min(Instant::now() + DECLINED_TIME);
                        }
                    }
                },
                Message::LinkDone { id } => {
                    if link.take_if(|shown| shown.elicitation == id).is_some() {
                        self.show_work(method, None).await;
                    }
                }
                Message::Withdrawn { id } => {
                    let same = |shown: &mut Shown| {
                        let request = shown.request.as_ref();
                        request.is_some_and(|request| request.get() == id.get())
                    };
                    if let Some(shown) = link.take_if(same) {
                        if let Some(request) = shown.request {
                            self.answer_link(&request, "cancel")?;
                        }
                        self.show_work(method, None).await;
                    }
                }
                other => {
                    self.follow(other)?;
                }
            }
        };
        // The only sure way to stop what the agent does for a login. The next choice needs a new
        // process.
        self.end_process().await;
        Ok(Outcome::Failed(failed))
    }

    async fn run_in_terminal(
        &mut self,
        method: &Method,
        place: &Place,
        folder: &Folder,
    ) -> Result<Outcome, Trouble> {
        let ended = match self.open_terminal(method, place, folder).await {
            Ok(ended) => ended,
            Err(problem) => return Ok(Outcome::Failed(Some(problem))),
        };
        self.show_work(method, None).await;
        self.send(Task::ShowTerminal {
            term_id: place.term_id,
            screen: Arc::clone(&ended.screen),
        })
        .await;
        self.running = Some(ended);

        let until = Instant::now() + self.agents.sign_in_time;
        let outcome = loop {
            match self.next(until).await {
                Ok(Next::Terminal(Ended { closed: true, .. }))
                | Ok(Next::Command(Command::Cancel)) => break Outcome::Failed(None),
                Ok(Next::Terminal(Ended { code: Some(0), .. })) => break Outcome::Success,
                Ok(Next::Terminal(Ended {
                    code: Some(code), ..
                })) => {
                    let text = format!("The command ended with code {code}, so it did not sign in");
                    break Outcome::Failed(Some(text));
                }
                Ok(Next::Terminal(_)) => {}
                Ok(Next::Command(Command::Link { .. })) => {}
                Ok(Next::Command(command)) => self.refuse_second(&command).await,
                Ok(Next::Message(message)) => {
                    self.follow(*message)?;
                }
                Ok(Next::TimeIsUp) => break Outcome::Failed(Some(self.too_long())),
                Err(Trouble::Closing) => return Err(Trouble::Closing),
                // The login is a process of its own, and goes on without this one.
                Err(_) => self.end_process().await,
            }
        };
        self.end_terminal().await;
        Ok(outcome)
    }

    async fn open_terminal(
        &self,
        method: &Method,
        place: &Place,
        folder: &Folder,
    ) -> Result<Running, String> {
        let terminals = self.terminals.upgrade().ok_or("The connection has ended")?;
        let program = self.agents.program(&self.claim.agent);
        let passed = program.as_ref().map_or(&[][..], |program| &program.env);
        let clean = environment::for_agent(passed);
        let command = term::program(&method.command, clean, &method.env, &folder.0);
        let screen = terminals
            .open(
                place.term_id,
                Some(self.claim.agent.clone()),
                command,
                place.cols,
                place.rows,
            )
            .await?;
        Ok(Running {
            term_id: place.term_id,
            ended: screen.watch(),
            screen,
            _program: program,
        })
    }

    /// Ends the terminal, if its program has not ended by itself. The app gets `term_exit` before
    /// this returns, unless it closed the terminal itself.
    async fn end_terminal(&mut self) {
        let Some(Running {
            term_id,
            screen,
            mut ended,
            _program,
        }) = self.running.take()
        else {
            return;
        };
        let by_itself = ended.borrow().code.is_some();
        if by_itself {
            // All of its output first.
            let reported = ended.wait_for(|ended| ended.reported);
            if matches!(
                tokio::time::timeout(TERMINAL_TIME, reported).await,
                Ok(Ok(_))
            ) {
                return;
            }
        }
        if let Some(terminals) = self.terminals.upgrade() {
            terminals.close(term_id, Some(&screen));
        }
        let dead = ended.wait_for(|ended| ended.dead);
        let _ = tokio::time::timeout(TERMINAL_TIME, dead).await;
        self.send(Task::EndTerminal { term_id, screen }).await;
    }

    async fn end_process(&mut self) {
        if let Some(process) = self.process.take() {
            process.end().await;
        }
    }

    async fn end_everything(&mut self) {
        let process = self.process.take();
        let end_process = async {
            if let Some(process) = process {
                process.end().await;
            }
        };
        tokio::join!(end_process, self.end_terminal());
    }

    // ---- Talking to the agent ----

    async fn next(&mut self, until: Instant) -> Result<Next, Trouble> {
        let process = &mut self.process;
        let line = async {
            match process {
                Some(process) => process.next_line().await,
                None => std::future::pending().await,
            }
        };
        let running = &mut self.running;
        let terminal = async {
            if let Some(running) = running
                && running.ended.changed().await.is_ok()
            {
                *running.ended.borrow_and_update()
            } else {
                std::future::pending().await
            }
        };
        tokio::select! {
            biased;
            () = self.claim.closing.cancelled() => Err(Trouble::Closing),
            command = self.commands.recv() => {
                command.map(Next::Command).ok_or(Trouble::Closing)
            }
            ended = terminal => Ok(Next::Terminal(ended)),
            // Before the messages, so that an agent that never stops sending cannot stay.
            () = tokio::time::sleep_until(until) => Ok(Next::TimeIsUp),
            line = line => Ok(Next::Message(Box::new(acp::read(&mut line?)?))),
        }
    }

    /// Sends a request and waits for its answer. Nothing else can happen meanwhile.
    async fn call<T: DeserializeOwned>(
        &mut self,
        method: &str,
        params: Value,
        time: Duration,
    ) -> Result<T, Trouble> {
        let id = self.request(method, params)?;
        let until = Instant::now() + time;
        loop {
            match self.next(until).await? {
                Next::Message(message) => match *message {
                    Message::Response { id: other, result } if other == id => {
                        let result = result.map_err(Trouble::Refused)?;
                        return serde_json::from_str(result.get())
                            .map_err(|_| Broken::Unreadable.into());
                    }
                    other => {
                        self.follow(other)?;
                    }
                },
                Next::Command(Command::Start { terminal, .. }) => {
                    let term_id = terminal.map(|place| place.term_id);
                    self.refuse("Wait until the agent is ready".to_owned(), term_id)
                        .await;
                }
                // The answer to these is the choice that follows.
                Next::Command(_) | Next::Terminal(_) => {}
                Next::TimeIsUp => return Err(Trouble::TimeIsUp),
            }
        }
    }

    /// Handles a message that nobody waits for. True when the status has changed.
    fn follow(&mut self, message: Message) -> Result<bool, Trouble> {
        match message {
            Message::AuthStatus(new) => {
                let changed = self.signed_in != new;
                self.signed_in = new;
                if changed {
                    self.note_status();
                }
                return Ok(changed);
            }
            Message::Elicitation { id, .. } => self.answer_link(&id, "decline")?,
            Message::Permission { id, .. } => {
                let outcome = json!({ "outcome": { "outcome": "cancelled" } });
                self.answer(&id, &outcome)?;
            }
            Message::Refused { id, code } => {
                let message = acp::refusal(&id, code);
                self.agent()?.send(&message)?;
            }
            Message::Response { .. }
            | Message::Update { .. }
            | Message::Withdrawn { .. }
            | Message::LinkDone { .. }
            | Message::Other => {}
        }
        Ok(false)
    }

    fn agent(&self) -> Result<&Process, Broken> {
        self.process.as_ref().ok_or(Broken::Gone)
    }

    fn request(&mut self, method: &str, params: Value) -> Result<i64, Broken> {
        self.last_id += 1;
        let id = self.last_id;
        let message = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        self.agent()?.send(&message)?;
        Ok(id)
    }

    fn answer(&self, id: &RawValue, result: &Value) -> Result<(), Broken> {
        self.agent()?
            .send(&json!({ "jsonrpc": "2.0", "id": id, "result": result }))
    }

    fn answer_link(&self, id: &RawValue, action: &str) -> Result<(), Broken> {
        self.answer(id, &json!({ "action": action }))
    }

    // ---- Talking to the app ----

    async fn send(&self, task: Task) {
        // If the app has gone, or does not read, there is nobody to tell.
        let _ = tokio::time::timeout(SEND_TIME, self.to_app.send(task)).await;
    }

    async fn show(&self, state: State) {
        let agent = self.claim.agent.clone();
        self.send(Task::Send(ToApp::SignIn { agent, state })).await;
    }

    async fn show_choice(&self, error: Option<String>) {
        self.show(State::Choose {
            status: self.signed_in.status,
            accounts: self.signed_in.accounts.clone(),
            methods: self.methods.clone(),
            can_sign_out: self.can_sign_out,
            error,
        })
        .await;
    }

    async fn show_work(&self, method: &Method, link: Option<&Shown>) {
        self.show(State::Working {
            method_id: method.id.clone(),
            link: link.map(|shown| shown.link.clone()),
        })
        .await;
    }

    async fn refuse(&self, message: String, term_id: Option<u32>) {
        let agent = self.claim.agent.clone();
        let error = ToApp::sign_in_error(agent, term_id, message);
        self.send(Task::Send(error)).await;
    }

    async fn refuse_second(&self, command: &Command) {
        let term_id = match command {
            Command::Start { terminal, .. } => terminal.as_ref().map(|place| place.term_id),
            _ => None,
        };
        let text = "A sign-in is already running. Cancel it first";
        self.refuse(text.to_owned(), term_id).await;
    }

    fn name(&self) -> String {
        let program = self.agents.program(&self.claim.agent);
        program.map_or_else(|| "The agent".to_owned(), |program| program.name.clone())
    }

    fn reported(&self, problem: &RpcError) -> String {
        let message = label(&problem.message, MAX_ERROR);
        format!("{} reported an error: {message}", self.name())
    }

    fn too_long(&self) -> String {
        "Signing in took too long, so ADE stopped it".to_owned()
    }

    fn explain(&self, trouble: &Trouble) -> String {
        match trouble {
            Trouble::Closing => String::new(),
            Trouble::Broken(Broken::Gone) => format!("{} stopped unexpectedly", self.name()),
            Trouble::Broken(Broken::TooLarge | Broken::Unreadable) => {
                format!("{} sent something that ADE cannot read", self.name())
            }
            Trouble::Refused(problem) => self.reported(problem),
            Trouble::TimeIsUp => format!("{} did not answer in time", self.name()),
        }
    }

    fn closed(&self, trouble: Trouble) -> End {
        End::Closed(match trouble {
            Trouble::Closing => None,
            trouble => Some(self.explain(&trouble)),
        })
    }
}

/// Checks a request to open a link. An error has the request back, and what is wrong with the
/// link, if it is one.
fn shown_link(
    ask: Elicitation,
    request: Box<RawValue>,
) -> Result<Shown, (Box<RawValue>, Option<&'static str>)> {
    let url = match (ask.mode.as_str(), ask.url) {
        ("url", Some(url)) => url,
        _ => return Err((request, None)),
    };
    if let Err(problem) = check_link(&url) {
        return Err((request, Some(problem)));
    }
    Ok(Shown {
        link: Link {
            id: crate::random_id(),
            url,
            message: paragraph(&ask.message),
        },
        elicitation: ask.elicitation_id.unwrap_or_default(),
        request: Some(request),
    })
}
