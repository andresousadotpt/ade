//! One session with a real agent: starts the agent when it is needed, and runs the turns.
//!
//! One task looks after each session, so everything here happens in order. The task stays when
//! the agent ends, and starts it again for the next message.

use std::collections::VecDeque;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde_json::value::RawValue;
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio::time::Instant;

use crate::acp::{self, Broken, Message, Settings, Update};
use crate::agents::{Agents, Command, FULL, lock};
use crate::describe::visible_line;
use crate::log;
use crate::model::{Action, Level};
use crate::process::{Errors, Process};
use crate::store::{self, Saved, Work};
use crate::transcript::{TooMuch, Transcript};

/// How long an agent may take to start, and to answer everything except a prompt.
const SETUP_TIME: Duration = Duration::from_secs(60);
/// How long an agent may take to stop a turn. Then its process ends.
const STOP_TIME: Duration = Duration::from_secs(10);
/// Text that arrives outside a turn is closed when no more comes for this long.
const PAUSE: Duration = Duration::from_millis(500);
/// How much may wait for the disk before the server stops reading from the agent.
const MAX_UNSAVED: usize = 64;
const MAX_UNSAVED_BYTES: usize = 8 * 1024 * 1024;
const MAX_ERROR: usize = 500;

const BUSY: &str = "The agent is still working. Wait until it is done, or stop it";

/// The agent of a session, ready for prompts.
struct Agent {
    process: Process,
    /// Its own id of the session.
    session: String,
    last_id: i64,
    /// The mode that it last reported.
    mode: Option<String>,
    /// The setting that holds the mode, if the agent has one.
    mode_option: Option<String>,
}

/// Why a turn ended.
enum End {
    /// The agent gave this reason.
    Reason(String),
    /// The agent answered with an error. It still runs.
    Refused(acp::RpcError),
    /// The user stopped it, and the process must end.
    Stopped,
    /// The process must end, and the user should read why.
    Failed(String),
    /// The server stops.
    Closing,
}

impl From<Broken> for End {
    fn from(broken: Broken) -> Self {
        let text = match broken {
            Broken::Gone => {
                "The agent stopped unexpectedly. Send a message to start it again".to_owned()
            }
            Broken::TooLarge => too_much(),
            Broken::Unreadable => "The agent sent something that ADE cannot read, so ADE ended \
                                   it. Send a message to start it again"
                .to_owned(),
        };
        Self::Failed(text)
    }
}

impl From<TooMuch> for End {
    fn from(_: TooMuch) -> Self {
        Self::Failed(too_much())
    }
}

fn too_much() -> String {
    "The agent sent more than ADE accepts, so ADE ended it. Send a message to start it again"
        .to_owned()
}

/// What can happen next in a session.
#[expect(
    clippy::large_enum_variant,
    reason = "there is only one, and it moves once"
)]
enum Next {
    Message(Message, usize),
    Command(Command),
    TimeIsUp,
}

/// When the parts of the first answer happened, to measure who is slow.
struct Clock {
    received: std::time::Instant,
    sent: std::time::Instant,
}

pub struct Conversation {
    agents: Arc<Agents>,
    id: String,
    commands: mpsc::Receiver<Command>,
    idle: Arc<Mutex<Option<std::time::Instant>>>,
    agent: Option<Agent>,
    transcript: Transcript,
    unsaved: VecDeque<(usize, Saved)>,
    /// The agent's own id of a new session, until it is saved.
    remember: Option<String>,
    /// The agent has done something in its session. Before that, many agents have nothing on disk
    /// that they could continue.
    worked: bool,
    /// The next start of the agent is for a message that waited for a sign-in.
    after_sign_in: bool,
}

impl Conversation {
    pub fn new(
        agents: Arc<Agents>,
        id: String,
        commands: mpsc::Receiver<Command>,
        idle: Arc<Mutex<Option<std::time::Instant>>>,
    ) -> Self {
        Self {
            agents,
            id,
            commands,
            idle,
            agent: None,
            transcript: Transcript::default(),
            unsaved: VecDeque::new(),
            remember: None,
            worked: false,
            after_sign_in: false,
        }
    }

    pub async fn run(mut self, first: Option<(Transcript, String, std::time::Instant)>) {
        if let Some((transcript, text, received)) = first {
            self.transcript = transcript;
            if self.turn(&text, received).await.is_err() {
                return;
            }
        }
        loop {
            let resting = self.agent.is_some() && !self.transcript.has_open_asks();
            *lock(&self.idle) = resting.then(std::time::Instant::now);
            let until = self
                .transcript
                .has_open_text()
                .then(|| Instant::now() + PAUSE);
            let result = match self.next(until).await {
                Ok(Next::Command(Command::Prompt {
                    text,
                    received,
                    reply,
                })) => {
                    *lock(&self.idle) = None;
                    let accepted = self.accept(text.clone()).await;
                    let start = accepted.is_ok();
                    // The app may have gone. The text is saved either way.
                    let _ = reply.send(accepted);
                    if start {
                        self.turn(&text, received).await
                    } else {
                        Ok(())
                    }
                }
                Ok(Next::Command(Command::Retry { received, reply })) => {
                    *lock(&self.idle) = None;
                    let (accepted, text) = match self.accept_again().await {
                        Ok(text) => (Ok(()), Some(text)),
                        Err(problem) => (Err(problem), None),
                    };
                    let _ = reply.send(accepted);
                    match text {
                        Some(text) => {
                            // The user may have signed in without ADE. A process that started
                            // before that can still hold the old state.
                            self.end_agent().await;
                            self.after_sign_in = true;
                            self.turn(&text, received).await
                        }
                        None => Ok(()),
                    }
                }
                Ok(Next::Command(Command::Release)) => {
                    if !self.transcript.has_open_asks() {
                        self.end_agent().await;
                    }
                    Ok(())
                }
                Ok(Next::Command(command)) => self.obey(command),
                Ok(Next::Message(message, bytes)) => self.follow(message, bytes),
                Ok(Next::TimeIsUp) => {
                    self.transcript.close_text();
                    self.save();
                    Ok(())
                }
                Err(end) => Err(end),
            };
            match result {
                Ok(()) => {}
                Err(End::Closing) => return self.end_agent().await,
                Err(end) => {
                    self.end_agent().await;
                    // An agent that ends while it rests is nothing to report. The next message
                    // starts it again.
                    if self.transcript.has_open_rows() {
                        self.finish(&end);
                    }
                }
            }
        }
    }

    /// Checks that a message can go to the agent, and saves it.
    async fn accept(&mut self, text: String) -> Result<(), String> {
        let agent = self.agent_id();
        if self.agents.program(&agent).is_none() {
            return Err(format!("this server has no agent \"{agent}\""));
        }
        if text.trim().is_empty() {
            return Err("write a message first".to_owned());
        }
        self.transcript.user(text);
        self.save_now().await
    }

    /// Finds the message that waits for a sign-in, and saves that it goes to the agent again.
    async fn accept_again(&mut self) -> Result<String, String> {
        let num = self.agents.store.session_num(&self.id).unwrap_or_default();
        let refused = self
            .agents
            .store
            .read(move |conn| store::read_refused_message(conn, num))
            .await
            .map_err(|_| "ADE cannot read this session")?;
        let text = refused.ok_or("no message waits for a sign-in")?;
        self.transcript.begin();
        self.save_now().await?;
        Ok(text)
    }

    async fn save_now(&mut self) -> Result<(), String> {
        let saved = self
            .agents
            .store
            .save(&self.id, self.transcript.take())
            .map_err(|error| error.to_string())?;
        match saved.await {
            Ok(saved) => saved.map(drop),
            Err(_) => Err("the server is stopping".to_owned()),
        }
    }

    fn agent_id(&self) -> String {
        let sessions = self.agents.store.sessions();
        let sessions = sessions.borrow();
        sessions
            .get(&self.id)
            .map(|entry| entry.session.agent.clone())
            .unwrap_or_default()
    }

    fn agent_name(&self) -> String {
        let id = self.agent_id();
        match self.agents.program(&id) {
            Some(program) => program.name.clone(),
            None => id,
        }
    }

    /// Runs one turn, whose text is already saved. An error means that the server stops.
    async fn turn(&mut self, text: &str, received: std::time::Instant) -> Result<(), End> {
        let end = match self.work(text, received).await {
            Ok(end) | Err(end) => end,
        };
        match end {
            // The next server adds a notice to a turn that was cut.
            End::Closing => {
                self.end_agent().await;
                return Err(end);
            }
            End::Stopped | End::Failed(_) => self.end_agent().await,
            End::Reason(_) | End::Refused(_) => {}
        }
        self.finish(&end);
        Ok(())
    }

    /// Closes the turn, with a notice if the user should know why it ended.
    fn finish(&mut self, end: &End) {
        let error = |text: &str| Some((Level::Error, text.to_owned(), None));
        let info = |text: &str| Some((Level::Info, text.to_owned(), None));
        let notice = match end {
            End::Closing => None,
            End::Stopped => info("Stopped"),
            End::Failed(text) => error(text),
            End::Refused(problem) if problem.code == acp::AUTH_REQUIRED => {
                let text = format!("{} is not signed in", self.agent_name());
                Some((Level::Error, text, Some(Action::SignIn)))
            }
            End::Refused(problem) => error(&format!(
                "{} reported an error: {}",
                self.agent_name(),
                shown_error(&problem.message)
            )),
            End::Reason(reason) => match reason.as_str() {
                "end_turn" => None,
                "cancelled" => info("Stopped"),
                "max_tokens" => info("The reply was cut off. Send \"continue\" to go on"),
                "max_turn_requests" => info("Step limit reached. Send \"continue\" to go on"),
                "refusal" => error("The agent refused"),
                other => info(&format!("The agent ended with: {}", shown_error(other))),
            },
        };
        self.transcript.finish(notice);
        self.save();
    }

    async fn work(&mut self, text: &str, received: std::time::Instant) -> Result<End, End> {
        if self.agent.is_none()
            && let Err(end) = self.connect().await
        {
            // It has no session, so it is of no use.
            self.end_agent().await;
            return Err(end);
        }
        self.set_ask_mode().await?;

        let prompt = json!([{ "type": "text", "text": text }]);
        let params = json!({ "sessionId": self.agent()?.session, "prompt": prompt });
        let id = self.request("session/prompt", params)?;
        let mut clock = Some(Clock {
            received,
            sent: std::time::Instant::now(),
        });
        let mut stop_by = None;
        loop {
            match self.next(stop_by).await? {
                Next::Message(
                    Message::Response {
                        id: answered,
                        result,
                    },
                    _,
                ) if answered == id => {
                    return match result {
                        Ok(result) => match read::<acp::Prompted>(&result) {
                            Ok(prompted) => {
                                self.worked = true;
                                Ok(End::Reason(prompted.stop_reason))
                            }
                            Err(_) => Err(Broken::Unreadable.into()),
                        },
                        // An error can be how an agent reacts to being stopped.
                        Err(_) if stop_by.is_some() => Ok(End::Reason("cancelled".to_owned())),
                        Err(problem) => Ok(End::Refused(problem)),
                    };
                }
                // Nobody will answer it any more.
                Next::Message(Message::Permission { id, .. }, _) if stop_by.is_some() => {
                    self.answer(&id, &cancelled())?;
                }
                Next::Message(message, bytes) => {
                    let arrived = std::time::Instant::now();
                    self.follow(message, bytes)?;
                    if self.transcript.has_open_text()
                        && let Some(clock) = clock.take()
                    {
                        self.report_time(&clock, arrived).await?;
                    }
                }
                Next::Command(Command::Stop) => {
                    self.stop_turn()?;
                    stop_by.get_or_insert(Instant::now() + STOP_TIME);
                }
                Next::Command(command) => self.obey(command)?,
                Next::TimeIsUp => return Err(End::Stopped),
            }
        }
    }

    /// Writes down how long the first text took, split between ADE and the agent.
    async fn report_time(&mut self, clock: &Clock, arrived: std::time::Instant) -> Result<(), End> {
        while !self.unsaved.is_empty() {
            self.saved().await?;
        }
        let ms = |from: std::time::Instant, to: std::time::Instant| {
            to.saturating_duration_since(from).as_secs_f64() * 1_000.0
        };
        let process = self.agent()?.process.id();
        log(format_args!(
            "{}: first text after {:.1} ms: before the prompt {:.1}, agent {:.1}, saving {:.1}. \
             Agent process {process}",
            self.id,
            ms(clock.received, std::time::Instant::now()),
            ms(clock.received, clock.sent),
            ms(clock.sent, arrived),
            ms(arrived, std::time::Instant::now()),
        ));
        Ok(())
    }

    // ---- Starting ----

    /// Starts the agent, and makes or continues its session.
    async fn connect(&mut self) -> Result<(), End> {
        let failed = |text: &str| End::Failed(text.to_owned());
        let agents = Arc::clone(&self.agents);
        let agent_id = self.agent_id();
        let program = agents
            .program(&agent_id)
            .ok_or_else(|| failed("This server does not have this agent any more"))?;
        let num = agents.store.session_num(&self.id).unwrap_or_default();
        let live = agents
            .store
            .read(move |conn| store::read_live(conn, num))
            .await
            .ok()
            .flatten()
            .ok_or_else(|| failed("ADE cannot read this session"))?;
        if !Path::new(&live.folder).is_dir() {
            return Err(failed("The folder of this session does not exist any more"));
        }
        self.transcript.set_folder(live.folder.clone());

        let place = if std::mem::take(&mut self.after_sign_in) {
            agents.room_after_sign_in(&agent_id).await
        } else {
            agents.room().await
        };
        let place = place.ok_or_else(|| failed(FULL))?;
        let process = Process::start(program, Path::new(&live.folder), place, Errors::Log)
            .map_err(|error| End::Failed(format!("{} cannot start: {error}", program.name)))?;
        self.agent = Some(Agent {
            process,
            session: String::new(),
            last_id: 0,
            mode: None,
            mode_option: None,
        });

        // A session supports nothing extra. Signing in has a process of its own.
        let params = acp::initialize(&json!({}));
        let started: acp::Initialized = self.call("initialize", params).await?;
        if started.protocol_version != 1 {
            return Err(failed("This agent speaks another version of the protocol"));
        }

        let mut params = json!({ "cwd": live.folder, "mcpServers": [] });
        let can = started.agent_capabilities;
        let settings: Settings = match live.agent_session {
            None => {
                let mut settings: Settings = self.call("session/new", params).await?;
                let session = settings.session_id.take();
                let session = session.ok_or(End::from(Broken::Unreadable))?;
                self.remember = Some(session.clone());
                self.worked = false;
                self.agent()?.session = session;
                if program.ask_mode.is_none() {
                    let text = format!("{} decides by itself when to ask", program.name);
                    self.transcript.notice(Level::Info, text);
                    self.save();
                }
                settings
            }
            Some(session) => {
                params["sessionId"] = session.clone().into();
                self.agent()?.session = session;
                // Loading repeats the old messages. They arrive before the answer, and `call`
                // ignores them.
                let method = if can.session_capabilities.resume.is_some() {
                    "session/resume"
                } else if can.load_session {
                    "session/load"
                } else {
                    return Err(failed(
                        "This agent cannot continue an earlier session. Start a new session",
                    ));
                };
                self.call(method, params).await?
            }
        };
        let agent = self.agent()?;
        let option = settings.mode_option();
        agent.mode_option = option.as_ref().map(|option| option.id.clone());
        agent.mode = option
            .map(|option| option.current)
            .or(settings.modes.map(|modes| modes.current_mode_id));
        Ok(())
    }

    /// Makes sure that the agent is in the mode that asks for approval, before every turn. An
    /// earlier answer, or the agent itself, can have changed it.
    async fn set_ask_mode(&mut self) -> Result<(), End> {
        let agent_id = self.agent_id();
        let agents = Arc::clone(&self.agents);
        let Some(wanted) = agents
            .program(&agent_id)
            .and_then(|program| program.ask_mode.as_deref())
        else {
            return Ok(());
        };
        let agent = self.agent()?;
        if agent.mode.as_deref() == Some(wanted) {
            return Ok(());
        }
        let session = agent.session.clone();
        if let Some(option) = agent.mode_option.clone() {
            let params = json!({ "sessionId": session, "configId": option, "value": wanted });
            let settings: Settings = self.call("session/set_config_option", params).await?;
            self.agent()?.mode = settings.mode_option().map(|option| option.current);
        } else if agent.mode.is_some() {
            let params = json!({ "sessionId": session, "modeId": wanted });
            // The answer says nothing about the mode. An agent that chose another one reports it
            // before the answer.
            agent.mode = None;
            self.call::<Value>("session/set_mode", params).await?;
            self.agent()?.mode.get_or_insert_with(|| wanted.to_owned());
        }
        if self.agent()?.mode.as_deref() == Some(wanted) {
            return Ok(());
        }
        Err(End::Failed(format!(
            "{} did not switch to the mode that asks for approval (\"{wanted}\"), so ADE did not \
             send your message",
            self.agent_name()
        )))
    }

    /// Sends a request and waits for its answer. Until then, the agent has no work, so its
    /// updates are not shown.
    async fn call<T: DeserializeOwned>(&mut self, method: &str, params: Value) -> Result<T, End> {
        let id = self.request(method, params)?;
        let until = Instant::now() + SETUP_TIME;
        loop {
            match self.next(Some(until)).await? {
                Next::Message(
                    Message::Response {
                        id: answered,
                        result,
                    },
                    _,
                ) if answered == id => {
                    let result = result.map_err(End::Refused)?;
                    return read(&result).map_err(|_| Broken::Unreadable.into());
                }
                Next::Message(Message::Permission { id, .. }, _) => {
                    self.answer(&id, &cancelled())?;
                }
                Next::Message(Message::Update { update, .. }, _) => {
                    if let Update::Mode(mode) = update {
                        self.agent()?.mode = Some(mode);
                    }
                }
                Next::Message(message, bytes) => self.follow(message, bytes)?,
                Next::Command(Command::Stop) => return Err(End::Stopped),
                Next::Command(command) => self.obey(command)?,
                Next::TimeIsUp => {
                    let text = format!("{} did not answer in time", self.agent_name());
                    return Err(End::Failed(text));
                }
            }
        }
    }

    // ---- During and between turns ----

    /// Waits for the next event. Nothing is lost if the caller stops waiting.
    async fn next(&mut self, until: Option<Instant>) -> Result<Next, End> {
        while self.unsaved.len() >= MAX_UNSAVED
            || self.unsaved.iter().map(|(bytes, _)| bytes).sum::<usize>() >= MAX_UNSAVED_BYTES
        {
            self.saved().await?;
        }
        let agent = &mut self.agent;
        let line = async {
            match agent {
                Some(agent) => agent.process.next_line().await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            biased;
            () = self.agents.stop.cancelled() => Err(End::Closing),
            command = self.commands.recv() => {
                command.map(Next::Command).ok_or(End::Closing)
            }
            line = line => {
                let mut line = line?;
                Ok(Next::Message(acp::read(&mut line)?, line.len()))
            }
            () = tokio::time::sleep_until(until.unwrap_or_else(Instant::now)),
                if until.is_some() => Ok(Next::TimeIsUp),
        }
    }

    /// Handles a message that is not the answer to a waiting request.
    fn follow(&mut self, message: Message, bytes: usize) -> Result<(), End> {
        match message {
            Message::Update { session, update } if session == self.agent()?.session => {
                self.worked |= matches!(update, Update::Text { .. } | Update::Tool { .. });
                match update {
                    Update::Text { text, message_id } => self.transcript.text(&text, message_id),
                    Update::Tool { patch, new } => self.transcript.tool(patch, new, bytes)?,
                    Update::Mode(mode) => self.agent()?.mode = Some(mode),
                    Update::Other => {}
                }
            }
            Message::Permission { id, ask } => {
                if ask.session != self.agent()?.session {
                    self.answer(&id, &cancelled())?;
                } else if let Some(id) = self.transcript.ask(id, ask, bytes)? {
                    self.answer(&id, &cancelled())?;
                }
            }
            Message::Withdrawn { id } => {
                if let Some(id) = self.transcript.withdraw(&id) {
                    self.answer(&id, &cancelled())?;
                }
            }
            Message::Refused { id, code } => {
                self.agent()?.process.send(&acp::refusal(&id, code))?;
            }
            Message::Elicitation { id, .. } => {
                let message = acp::refusal(&id, acp::METHOD_NOT_FOUND);
                self.agent()?.process.send(&message)?;
            }
            Message::Update { .. }
            | Message::Response { .. }
            | Message::LinkDone { .. }
            | Message::AuthStatus(_)
            | Message::Other => {}
        }
        self.save();
        Ok(())
    }

    /// Handles a command that does not start or stop a turn.
    fn obey(&mut self, command: Command) -> Result<(), End> {
        match command {
            Command::Prompt { reply, .. } | Command::Retry { reply, .. } => {
                let _ = reply.send(Err(BUSY.to_owned()));
            }
            Command::Answer {
                row_id,
                option_id,
                reply,
            } => match self.transcript.answer(&row_id, &option_id) {
                Ok(request) => {
                    let outcome = json!({ "outcome": "selected", "optionId": option_id });
                    let sent = self.answer(&request, &json!({ "outcome": outcome }));
                    self.save();
                    let _ = reply.send(Ok(()));
                    sent?;
                }
                Err(problem) => {
                    let _ = reply.send(Err(problem.to_owned()));
                }
            },
            // Between turns, there can still be an approval for work in the background.
            Command::Stop if self.transcript.has_open_rows() => self.stop_turn()?,
            Command::Stop | Command::Release => {}
        }
        Ok(())
    }

    /// Asks the agent to stop, and answers everything that it still waits for.
    fn stop_turn(&mut self) -> Result<(), End> {
        let params = json!({ "sessionId": self.agent()?.session });
        let cancel = json!({ "jsonrpc": "2.0", "method": "session/cancel", "params": params });
        self.agent()?.process.send(&cancel)?;
        for request in self.transcript.cancel_asks() {
            self.answer(&request, &cancelled())?;
        }
        self.save();
        Ok(())
    }

    fn agent(&mut self) -> Result<&mut Agent, End> {
        self.agent.as_mut().ok_or(End::from(Broken::Gone))
    }

    fn request(&mut self, method: &str, params: Value) -> Result<i64, End> {
        let agent = self.agent()?;
        agent.last_id += 1;
        let id = agent.last_id;
        let message = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        agent.process.send(&message)?;
        Ok(id)
    }

    fn answer(&mut self, id: &RawValue, result: &Value) -> Result<(), End> {
        let message = json!({ "jsonrpc": "2.0", "id": id, "result": result });
        Ok(self.agent()?.process.send(&message)?)
    }

    async fn end_agent(&mut self) {
        if let Some(agent) = self.agent.take() {
            agent.process.end().await;
        }
    }

    /// Queues what the transcript has collected.
    fn save(&mut self) {
        let mut work: Work = self.transcript.take();
        if work.bodies.is_empty() {
            return;
        }
        if self.worked {
            work.agent_session = self.remember.take();
        }
        let bytes = work.size();
        match self.agents.store.save(&self.id, work) {
            Ok(saved) => self.unsaved.push_back((bytes, saved)),
            Err(error) => log(format_args!("{}: {error:#}", self.id)),
        }
    }

    /// Waits until the oldest queued work is on disk.
    async fn saved(&mut self) -> Result<(), End> {
        let Some((_, saved)) = self.unsaved.front_mut() else {
            return Ok(());
        };
        let saved = saved.await;
        self.unsaved.pop_front();
        match saved {
            Ok(Ok(_)) => Ok(()),
            Ok(Err(error)) => Err(End::Failed(format!("ADE cannot save the answer: {error}"))),
            Err(_) => Err(End::Closing),
        }
    }
}

fn cancelled() -> Value {
    json!({ "outcome": { "outcome": "cancelled" } })
}

fn read<T: DeserializeOwned>(result: &RawValue) -> serde_json::Result<T> {
    serde_json::from_str(result.get())
}

/// The agent's own words, for a notice.
fn shown_error(text: &str) -> String {
    visible_line(text).chars().take(MAX_ERROR).collect()
}
