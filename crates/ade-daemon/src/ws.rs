//! One WebSocket: a loop that reads commands and a loop that sends.
//!
//! **No gap and no repeat.** A subscription is only the number of the last event sent. Whenever a
//! commit happens, the sending loop reads the events after that number from the database. A replay
//! and live events are the same read, so there is no border between them where an event could be
//! lost or sent twice.
//!
//! **Slow apps.** Events for a slow app wait in the database, not in memory. When the app is ready
//! again, the read finds out how much it missed, and answers with a reset if that is too much.

use std::collections::{BTreeMap, HashMap};
use std::ops::ControlFlow;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::Result;
use axum::extract::ws::{CloseFrame, Message, WebSocket, close_code};
use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use portable_pty::CommandBuilder;
use serde::{Deserialize, Serialize};
use tokio::sync::{Notify, mpsc, oneshot};
use tokio::time::Instant;
use tokio_util::sync::DropGuard;
use tokio_util::task::TaskTracker;

use crate::agents::{Command, Reply, Then, lock};
use crate::comments::{self, Comment};
use crate::copies::Place;
use crate::http;
use crate::lines::Line;
use crate::model::{Content, EventBody, Queue, Queued, Said, Session, Turn, When};
use crate::named::{self, Named};
use crate::outside::Outside;
use crate::phones::{self, Closing, Presence};
use crate::problems::Problem;
use crate::project_commands::{self, Button};
use crate::signin::{self, SignIn};
use crate::store::{self, Pull};
use crate::term::{Mode, Output, Screen, Terminal};
use crate::turns::{self, LastTurn};
use crate::{App, log};

const HELLO_TIME: Duration = Duration::from_secs(5);
/// Closes a connection of someone that may not come back with the same key.
pub const REMOVED: u16 = 4401;
/// How often someone far away must give a sign of life, and how long it may be silent.
const KEEP_ALIVE: Duration = Duration::from_secs(10);
const MAX_SILENCE: Duration = Duration::from_secs(25);
/// How long a removed phone gets to read why its connection closes.
const GOODBYE_TIME: Duration = Duration::from_millis(500);
/// At most 4 `session` messages a second for each session.
const SESSION_PAUSE: Duration = Duration::from_millis(250);
/// Collects terminal output into fewer messages. The first output after a pause goes at once.
const TERMINAL_PAUSE: Duration = Duration::from_millis(4);
/// After output, the server looks once what runs in a terminal. A quiet one is left alone.
const LOOK_PAUSE: Duration = Duration::from_millis(500);
const MAX_TERMINALS: usize = 16;
const NO_SIGN_IN: &str = "no sign-in for this agent is open";

#[derive(Deserialize)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
enum FromApp {
    Hello {
        /// Only the desktop sends it. A phone has shown its key before.
        token: Option<String>,
    },
    Subscribe {
        session_id: String,
        after_seq: i64,
    },
    Unsubscribe {
        session_id: String,
    },
    Prompt {
        session_id: String,
        text: String,
        #[serde(default)]
        images: Vec<String>,
        /// Paths in the folder of the session.
        #[serde(default)]
        files: Vec<String>,
        #[serde(default)]
        named: Vec<Named>,
        #[serde(default)]
        comments: Vec<Comment>,
        when: Option<When>,
        /// What other people wrote.
        outside: Option<Outside>,
    },
    WaitingRemove {
        session_id: String,
        id: String,
    },
    WaitingNow {
        session_id: String,
        id: String,
    },
    WaitingResume {
        session_id: String,
    },
    Answer {
        session_id: String,
        row_id: String,
        option_id: String,
    },
    Reply {
        session_id: String,
        row_id: String,
        result: Reaction,
        content: Option<Content>,
    },
    SetOption {
        session_id: String,
        option_id: String,
        value: String,
    },
    Stop {
        session_id: String,
    },
    AfterLimit {
        session_id: String,
        then: Then,
    },
    Retry {
        session_id: String,
    },
    SignInOpen {
        agent: String,
    },
    SignInStart {
        agent: String,
        method_id: String,
        term_id: Option<u32>,
        cols: Option<u16>,
        rows: Option<u16>,
    },
    SignInLink {
        agent: String,
        link_id: String,
        accept: bool,
    },
    SignInCancel {
        agent: String,
    },
    SignInClose {
        agent: String,
    },
    SignOut {
        agent: String,
    },
    TermOpen {
        term_id: u32,
        cols: u16,
        rows: u16,
        mode: Mode,
        /// The shell starts in the folder of this session.
        session_id: Option<String>,
        /// The id of a button of its project, which is typed into the shell.
        command: Option<String>,
    },
    TermInput {
        term_id: u32,
        data: String,
    },
    TermResize {
        term_id: u32,
        cols: u16,
        rows: u16,
    },
    TermAck {
        term_id: u32,
        bytes: usize,
    },
    TermClose {
        term_id: u32,
    },
    /// Whether someone looks at the app. Only a phone says it, for its notifications.
    Watching {
        on: bool,
    },
    Ping {
        id: serde_json::Value,
    },
}

/// What a phone sends to another server.
pub enum FromPhone {
    Hello,
    Watching,
    /// Written again, so that the other server reads the same as this one did.
    Other(String),
}

/// The error is a message for the phone.
pub fn read_from_phone(text: &str) -> Result<FromPhone, String> {
    let refused = |problem: String| {
        let error = ToApp::error(problem);
        serde_json::to_string(&error).unwrap_or_default()
    };
    let unreadable = |error| refused(format!("cannot read this message: {error}"));
    let value: serde_json::Value = serde_json::from_str(text).map_err(unreadable)?;
    match FromApp::deserialize(&value).map_err(unreadable)? {
        FromApp::Hello { .. } => Ok(FromPhone::Hello),
        FromApp::Watching { .. } => Ok(FromPhone::Watching),
        command if command.is_for_phones() => Ok(FromPhone::Other(value.to_string())),
        _ => Err(refused(NOT_FOR_PHONES.to_owned())),
    }
}

/// Whether a phone may see this message of another server.
pub fn is_for_phones(text: &str) -> bool {
    /// A second `type` is an error, so nobody can read another one than this.
    #[derive(Deserialize)]
    struct Kind<'a> {
        #[serde(rename = "type", borrow)]
        kind: std::borrow::Cow<'a, str>,
    }
    serde_json::from_str::<Kind<'_>>(text).is_ok_and(|one| {
        [
            "ready", "events", "reset", "session", "gone", "waiting", "turn", "options",
            "commands", "error", "pong", "problems",
        ]
        .contains(&&*one.kind)
    })
}

const NOT_FOR_PHONES: &str = "a phone cannot do this";

/// What the user does with a question.
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Reaction {
    Answered,
    Declined,
}

impl FromApp {
    /// What a phone may send. A new kind of message is not for phones until it is added here.
    fn is_for_phones(&self) -> bool {
        matches!(
            self,
            Self::Hello { .. }
                | Self::Subscribe { .. }
                | Self::Unsubscribe { .. }
                | Self::Prompt { .. }
                | Self::WaitingRemove { .. }
                | Self::WaitingNow { .. }
                | Self::WaitingResume { .. }
                | Self::Answer { .. }
                | Self::Reply { .. }
                | Self::Stop { .. }
                | Self::AfterLimit { .. }
                | Self::Watching { .. }
                | Self::Ping { .. }
        )
    }

    /// What works on a computer that only controls others: reading. The same rule for a new kind.
    fn is_for_clients(&self) -> bool {
        matches!(
            self,
            Self::Hello { .. }
                | Self::Subscribe { .. }
                | Self::Unsubscribe { .. }
                | Self::Ping { .. }
        )
    }
}

#[derive(Serialize)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum ToApp {
    Ready {
        sessions: Vec<Session>,
        problems: Vec<Problem>,
    },
    /// What is wrong with this computer, all of it again.
    Problems {
        problems: Vec<Problem>,
    },
    Reset {
        session_id: String,
        seq: i64,
    },
    Session {
        session: Box<Session>,
    },
    /// The user deleted these sessions.
    Gone {
        session_ids: Vec<String>,
    },
    /// The options of a session are not what they were.
    Options {
        session_id: String,
    },
    /// The commands of the agent are not what they were.
    Commands {
        session_id: String,
    },
    /// The messages that wait for the agent.
    Waiting {
        session_id: String,
        paused: bool,
        messages: Vec<Queued>,
    },
    Turn {
        session_id: String,
        turn: Turn,
    },
    /// The variables, or their last uses, are not what they were.
    Variables,
    /// Another command of a terminal waits, or one less. Apps ask again.
    Runs,
    /// The shared settings, or the machines that share them. Apps ask again.
    Shared,
    /// The accounts at code hosts. Only for the app on this computer.
    Code,
    /// The connected apps of this server, or what they may do. Apps ask again.
    Tools,
    /// The marketplace: a list, or an agent that is being installed. Apps ask again. `agents`: the
    /// ones that can be used here are not what they were, or the last use of one went otherwise.
    Market {
        agents: bool,
    },
    TermExit {
        term_id: u32,
        code: u32,
    },
    /// What runs in front of the shell now. Null when nothing does.
    TermRuns {
        term_id: u32,
        command: Option<String>,
    },
    SignIn {
        agent: String,
        state: signin::State,
    },
    Error {
        message: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        session_id: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        term_id: Option<u32>,
        /// Only when it is about a sign-in.
        #[serde(skip_serializing_if = "Option::is_none")]
        agent: Option<String>,
    },
    Pong {
        id: serde_json::Value,
    },
}

impl ToApp {
    fn error(message: impl Into<String>) -> Self {
        Self::Error {
            message: message.into(),
            session_id: None,
            term_id: None,
            agent: None,
        }
    }

    fn session_error(session_id: String, message: impl Into<String>) -> Self {
        Self::Error {
            message: message.into(),
            session_id: Some(session_id),
            term_id: None,
            agent: None,
        }
    }

    fn term_error(term_id: u32, message: impl Into<String>) -> Self {
        Self::Error {
            message: message.into(),
            session_id: None,
            term_id: Some(term_id),
            agent: None,
        }
    }

    /// `term_id` when it is about the terminal of the sign-in.
    pub fn sign_in_error(agent: String, term_id: Option<u32>, message: impl Into<String>) -> Self {
        Self::Error {
            message: message.into(),
            session_id: None,
            term_id,
            agent: Some(agent),
        }
    }
}

/// What the reading loop asks of the sending loop.
pub enum Task {
    Send(ToApp),
    /// Asks for a sign of life, which every browser gives by itself.
    KeepAlive,
    Subscribe {
        session_id: String,
        after: i64,
    },
    Unsubscribe {
        session_id: String,
    },
    ShowTerminal {
        term_id: u32,
        screen: Arc<Screen>,
    },
    HideTerminal {
        term_id: u32,
    },
    /// Says that this terminal has ended, unless the app knows it already.
    EndTerminal {
        term_id: u32,
        screen: Arc<Screen>,
    },
}

struct OpenTerminal {
    terminal: Terminal,
    /// The agent, when it belongs to a sign-in.
    agent: Option<String>,
}

/// The open terminals of one socket.
pub struct Terminals {
    open: Mutex<HashMap<u32, OpenTerminal>>,
    ready: Arc<Notify>,
    tasks: TaskTracker,
}

impl Terminals {
    /// Starts a program in a new terminal. An error is for the user to read.
    pub async fn open(
        &self,
        term_id: u32,
        agent: Option<String>,
        command: CommandBuilder,
        cols: u16,
        rows: u16,
    ) -> Result<Arc<Screen>, String> {
        let check = |open: &mut HashMap<u32, OpenTerminal>| {
            open.retain(|_, open| !open.terminal.is_finished());
            if open.contains_key(&term_id) {
                Err("this terminal is already open".to_owned())
            } else if open.len() >= MAX_TERMINALS {
                Err("too many terminals are open".to_owned())
            } else {
                Ok(())
            }
        };
        check(&mut lock(&self.open))?;
        let (ready, tasks) = (Arc::clone(&self.ready), self.tasks.clone());
        // Starting a program blocks for a few milliseconds.
        let terminal =
            tokio::task::spawn_blocking(move || Terminal::open(command, cols, rows, ready, &tasks))
                .await
                .map_err(|error| error.to_string())?
                .map_err(|error| format!("cannot open: {error:#}"))?;
        let screen = terminal.screen();
        let mut open = lock(&self.open);
        // A sign-in opens its terminal at the same time as the app opens others.
        check(&mut open)?;
        open.insert(term_id, OpenTerminal { terminal, agent });
        Ok(screen)
    }

    /// Ends a terminal, but only if it has this screen, when one is given.
    pub fn close(&self, term_id: u32, screen: Option<&Arc<Screen>>) -> bool {
        let mut open = lock(&self.open);
        let same = open
            .get(&term_id)
            .is_some_and(|t| screen.is_none_or(|screen| Arc::ptr_eq(&t.terminal.screen(), screen)));
        same && open.remove(&term_id).is_some()
    }

    /// Runs `action`, and gives the error to send if it fails.
    fn with(&self, term_id: u32, action: impl FnOnce(&Terminal) -> Result<()>) -> Option<Task> {
        let open = lock(&self.open);
        let Some(OpenTerminal { terminal, agent }) = open.get(&term_id) else {
            return Some(term_error(term_id, "this terminal is not open"));
        };
        // Its `term_exit` may still be on the way, so this is not a mistake of the app.
        if terminal.has_exited() {
            return None;
        }
        let message = action(terminal).err()?.to_string();
        Some(Task::Send(match agent {
            Some(agent) => ToApp::sign_in_error(agent.clone(), Some(term_id), message),
            None => ToApp::term_error(term_id, message),
        }))
    }
}

/// An open sign-in of this socket. Dropping it closes the sign-in.
struct OpenSignIn {
    commands: mpsc::Sender<signin::Command>,
    _closing: DropGuard,
}

type Sink = SplitSink<WebSocket, Message>;

/// Who is at the other end, by the port on which it came in.
pub enum Visitor {
    /// The app on this computer.
    App,
    /// The app on another computer. It has to show a pass.
    FarApp(Arc<Line>),
    Phone(phones::Connection),
}

/// What the loops have to know about it.
#[derive(Clone, Copy)]
struct Kind<'a> {
    phone: Option<&'a Presence>,
    /// The connection can break without a word.
    is_far: bool,
}

/// Serves one WebSocket until it ends, or until it is cut.
pub async fn run(socket: WebSocket, app: Arc<App>, visitor: Visitor) {
    let cut = app.cut_signal();
    tokio::select! {
        biased;
        // Leaving here drops the socket, which closes the connection without a goodbye,
        // and the terminals, which ends their programs.
        () = cut.cancelled() => {}
        () = async {
            let (mut sink, mut stream) = socket.split();
            match visitor {
                Visitor::App => {
                    let hello = said_hello(&mut stream, |token| app.token_matches(token).then_some(()));
                    if hello.await.is_none() {
                        return refuse(&mut sink).await;
                    }
                    let kind = Kind { phone: None, is_far: false };
                    serve(&mut sink, &mut stream, &app, kind).await;
                }
                Visitor::FarApp(line) => serve_far(&mut sink, &mut stream, &app, line).await,
                Visitor::Phone(phone) => serve_phone(&mut sink, &mut stream, &app, phone).await,
            }
        } => {}
    }
}

/// Like `serve`, until the pass of this app ends.
async fn serve_far(
    sink: &mut Sink,
    stream: &mut SplitStream<WebSocket>,
    app: &Arc<App>,
    line: Arc<Line>,
) {
    let ended = tokio::select! {
        ended = said_hello(stream, |pass| app.shared.passes.find(pass)) => ended,
        () = line.ended() => return,
    };
    drop(line);
    let Some((_, ended)) = ended else {
        return refuse(sink).await;
    };
    let kind = Kind {
        phone: None,
        is_far: true,
    };
    tokio::select! {
        biased;
        () = ended.cancelled() => {
            say_goodbye(sink, stream, REMOVED, "this computer may not use this server any more").await;
        }
        () = serve(sink, stream, app, kind) => {}
    }
}

/// Like `serve`, until the phone is removed.
async fn serve_phone(
    sink: &mut Sink,
    stream: &mut SplitStream<WebSocket>,
    app: &Arc<App>,
    phone: phones::Connection,
) {
    let phones::Connection { presence, closing } = phone;
    let kind = Kind {
        phone: Some(&presence),
        is_far: true,
    };
    let (code, reason) = tokio::select! {
        biased;
        // The other end is only dropped together with the phone.
        closing = closing => match closing.unwrap_or(Closing::Removed) {
            Closing::Removed => (REMOVED, "this phone was removed"),
            Closing::Replaced => (close_code::AGAIN, "this phone opened too many connections"),
        },
        () = async {
            if said_hello(stream, |_| Some(())).await.is_some() {
                serve(sink, stream, app, kind).await;
            } else {
                refuse(sink).await;
            }
        } => return,
    };
    say_goodbye(sink, stream, code, reason).await;
}

/// Closes with a reason. Waits for the answer of the other end, because closing with unread messages
/// can lose the code. What it still sends has no effect.
async fn say_goodbye(
    sink: &mut Sink,
    stream: &mut SplitStream<WebSocket>,
    code: u16,
    reason: &'static str,
) {
    let close = Message::Close(Some(CloseFrame {
        code,
        reason: reason.into(),
    }));
    let goodbye = async {
        if sink.send(close).await.is_ok() {
            while let Some(Ok(_)) = stream.next().await {}
        }
    };
    let _ = tokio::time::timeout(GOODBYE_TIME, goodbye).await;
}

async fn serve(
    sink: &mut Sink,
    stream: &mut SplitStream<WebSocket>,
    app: &Arc<App>,
    kind: Kind<'_>,
) {
    // Bounded: if the app sends commands but does not read answers, the server stops reading.
    let (tasks, queue) = mpsc::channel(256);
    let output_ready = Arc::new(Notify::new());
    tokio::select! {
        // An error means that the connection is gone, and there is nobody left to tell.
        _ = read_loop(stream, app, &tasks, &output_ready, kind) => {}
        _ = send_loop(sink, app, queue, &output_ready, kind) => {}
        _ = keep_alive(&tasks, kind) => {}
    }
}

/// For a visitor that did not show who it is.
async fn refuse(sink: &mut Sink) {
    let refusal = "the first message must be hello with the right token";
    let close = Message::Close(Some(CloseFrame {
        code: close_code::POLICY,
        reason: refusal.into(),
    }));
    // It may be gone already.
    let _ = send(sink, &ToApp::error(refusal)).await;
    let _ = sink.send(close).await;
}

/// Finds out when someone is gone without a word, and notes that a phone was here. Never ends for
/// the app on this computer.
async fn keep_alive(tasks: &mpsc::Sender<Task>, kind: Kind<'_>) -> Result<()> {
    if !kind.is_far {
        return std::future::pending().await;
    }
    loop {
        tokio::time::sleep(KEEP_ALIVE).await;
        if let Some(phone) = kind.phone {
            phone.seen();
        }
        tasks.send(Task::KeepAlive).await?;
    }
}

/// What `known` says about the token of the first message. None when that comes too late.
async fn said_hello<T>(
    stream: &mut SplitStream<WebSocket>,
    known: impl FnOnce(&[u8]) -> Option<T>,
) -> Option<T> {
    let first = tokio::time::timeout(HELLO_TIME, stream.next()).await;
    let Ok(Some(Ok(Message::Text(text)))) = first else {
        return None;
    };
    match serde_json::from_str(&text) {
        Ok(FromApp::Hello { token }) => known(token.unwrap_or_default().as_bytes()),
        _ => None,
    }
}

async fn send(sink: &mut Sink, message: &ToApp) -> Result<()> {
    let text = serde_json::to_string(message)?;
    Ok(sink.send(Message::Text(text.into())).await?)
}

// ---- Reading ----

async fn read_loop(
    stream: &mut SplitStream<WebSocket>,
    app: &Arc<App>,
    tasks: &mpsc::Sender<Task>,
    output_ready: &Arc<Notify>,
    kind: Kind<'_>,
) -> Result<()> {
    let is_phone = kind.phone.is_some();
    let terminals = Arc::new(Terminals {
        open: Mutex::default(),
        ready: Arc::clone(output_ready),
        tasks: app.tasks.clone(),
    });
    let mut sign_ins: HashMap<String, OpenSignIn> = HashMap::new();
    loop {
        let message = if kind.is_far {
            tokio::time::timeout(MAX_SILENCE, stream.next()).await?
        } else {
            stream.next().await
        };
        let Some(message) = message else {
            return Ok(());
        };
        let Message::Text(text) = message? else {
            continue;
        };
        let command = match serde_json::from_str::<FromApp>(&text) {
            Ok(command) if is_phone && !command.is_for_phones() => {
                let error = ToApp::error(NOT_FOR_PHONES);
                tasks.send(Task::Send(error)).await?;
                continue;
            }
            Ok(command) if app.client && !command.is_for_clients() => {
                let error = ToApp::error(http::ONLY_CONTROLS);
                tasks.send(Task::Send(error)).await?;
                continue;
            }
            Ok(command) => command,
            Err(error) => {
                let error = ToApp::error(format!("cannot read this message: {error}"));
                tasks.send(Task::Send(error)).await?;
                continue;
            }
        };
        let task = match command {
            FromApp::Hello { .. } => Some(Task::Send(ToApp::error("hello was already sent"))),
            FromApp::Watching { on } => {
                if let Some(phone) = kind.phone {
                    phone.watch(on);
                }
                None
            }
            FromApp::Subscribe {
                session_id,
                after_seq,
            } => Some(Task::Subscribe {
                session_id,
                after: after_seq.max(0),
            }),
            FromApp::Unsubscribe { session_id } => Some(Task::Unsubscribe { session_id }),
            FromApp::Prompt {
                session_id,
                text,
                images,
                files,
                named,
                comments,
                when,
                outside,
            } => {
                let received = std::time::Instant::now();
                let checked = match comments::check(&comments, &images) {
                    Ok(()) => app.agents.check_files(&session_id, &files).await,
                    Err(problem) => Err(problem),
                };
                let checked = match checked {
                    Ok(()) => named::check(app, &session_id, &text, named).await,
                    Err(problem) => Err(problem),
                };
                let found = match checked {
                    Ok(named) => app.agents.images.find(images).await.map(|all| (named, all)),
                    Err(problem) => Err(problem),
                };
                match found {
                    Ok((named, images)) => {
                        let said = Said {
                            text,
                            images,
                            files,
                            named,
                            comments,
                            from: None,
                            outside,
                        };
                        if app.agents.is_live(&session_id) {
                            ask_agent(app, tasks, session_id, |reply| Command::Prompt {
                                said,
                                when: when.unwrap_or(When::AfterTurn),
                                received,
                                reply,
                            });
                        } else {
                            prompt(app, tasks, session_id, said)?;
                        }
                        None
                    }
                    Err(problem) => Some(Task::Send(ToApp::session_error(session_id, problem))),
                }
            }
            FromApp::Answer { session_id, .. }
            | FromApp::Reply { session_id, .. }
            | FromApp::SetOption { session_id, .. }
            | FromApp::Stop { session_id }
            | FromApp::Retry { session_id }
            | FromApp::AfterLimit { session_id, .. }
            | FromApp::WaitingRemove { session_id, .. }
            | FromApp::WaitingNow { session_id, .. }
            | FromApp::WaitingResume { session_id }
                if !app.agents.is_live(&session_id) =>
            {
                let error = ToApp::session_error(session_id, "this session has no agent");
                Some(Task::Send(error))
            }
            FromApp::Answer {
                session_id,
                row_id,
                option_id,
            } => {
                ask_agent(app, tasks, session_id, |reply| Command::Answer {
                    row_id,
                    option_id,
                    reply,
                });
                None
            }
            FromApp::Reply {
                session_id,
                row_id,
                result,
                content,
            } => {
                let content = match result {
                    Reaction::Answered => Some(content.unwrap_or_default()),
                    Reaction::Declined => None,
                };
                ask_agent(app, tasks, session_id, |reply| Command::Reply {
                    row_id,
                    content,
                    reply,
                });
                None
            }
            FromApp::SetOption {
                session_id,
                option_id,
                value,
            } => {
                ask_agent(app, tasks, session_id, |reply| Command::SetOption {
                    option_id,
                    value,
                    reply,
                });
                None
            }
            FromApp::Stop { session_id } => app
                .agents
                .send(&session_id, Command::Stop)
                .err()
                .map(|error| Task::Send(ToApp::session_error(session_id, error.to_string()))),
            FromApp::Retry { session_id } => {
                let received = std::time::Instant::now();
                ask_agent(app, tasks, session_id, |reply| Command::Retry {
                    received,
                    reply,
                });
                None
            }
            FromApp::AfterLimit { session_id, then } => {
                let command = |reply| Command::AfterLimit { then, reply };
                ask_agent(app, tasks, session_id, command);
                None
            }
            FromApp::WaitingRemove { session_id, id } => {
                let command = |reply| Command::WaitingRemove { id, reply };
                ask_agent(app, tasks, session_id, command);
                None
            }
            FromApp::WaitingNow { session_id, id } => {
                let command = |reply| Command::WaitingNow { id, reply };
                ask_agent(app, tasks, session_id, command);
                None
            }
            FromApp::WaitingResume { session_id } => {
                let command = |reply| Command::WaitingResume { reply };
                ask_agent(app, tasks, session_id, command);
                None
            }
            FromApp::SignInOpen { agent } => match open_sign_in(app, tasks, &terminals, &agent) {
                Ok(open) => {
                    sign_ins.insert(agent, open);
                    None
                }
                Err(message) => Some(Task::Send(ToApp::sign_in_error(agent, None, message))),
            },
            FromApp::SignInStart {
                agent,
                method_id,
                term_id,
                cols,
                rows,
            } => {
                let terminal = match (term_id, cols, rows) {
                    (Some(term_id), Some(cols), Some(rows)) => Some(signin::Place {
                        term_id,
                        cols,
                        rows,
                    }),
                    _ => None,
                };
                let command = signin::Command::Start {
                    method_id,
                    terminal,
                };
                (!tell(&sign_ins, &agent, command))
                    .then(|| Task::Send(ToApp::sign_in_error(agent, term_id, NO_SIGN_IN)))
            }
            FromApp::SignOut { agent } => (!tell(&sign_ins, &agent, signin::Command::SignOut))
                .then(|| Task::Send(ToApp::sign_in_error(agent, None, NO_SIGN_IN))),
            // The sign-in can end just before these arrive, so that is not a mistake of the app.
            FromApp::SignInLink {
                agent,
                link_id,
                accept,
            } => {
                tell(&sign_ins, &agent, signin::Command::Link { link_id, accept });
                None
            }
            FromApp::SignInCancel { agent } => {
                tell(&sign_ins, &agent, signin::Command::Cancel);
                None
            }
            FromApp::SignInClose { agent } => {
                sign_ins.remove(&agent);
                None
            }
            FromApp::TermOpen {
                term_id,
                cols,
                rows,
                mode,
                session_id,
                command,
            } => {
                if mode == Mode::Flood && !app.bench {
                    Some(term_error(term_id, "flood needs a server with --bench"))
                } else {
                    let button = match (&session_id, &command) {
                        (Some(session), Some(id)) => {
                            project_commands::button(&app.agents, session, id)
                                .await
                                .map(Some)
                        }
                        (None, Some(_)) => Err("a command needs a session".to_owned()),
                        (_, None) => Ok(None),
                    };
                    let shell = match &button {
                        Ok(button) => shell(app, mode, session_id, button.as_ref()),
                        Err(error) => Err(error.clone()),
                    };
                    let opened = match shell {
                        Ok((command, place)) => {
                            let opened = terminals.open(term_id, None, command, cols, rows).await;
                            if let (Ok(Some(button)), Ok(_)) = (&button, &opened) {
                                // The shell reads it when it is ready.
                                let line = format!("{}\r", button.command);
                                let _ = terminals.with(term_id, |open| open.input(&line));
                            }
                            if let (Some(place), Ok(screen)) = (place, &opened) {
                                place.opened(screen);
                            }
                            opened
                        }
                        Err(error) => Err(error),
                    };
                    Some(match opened {
                        Ok(screen) => Task::ShowTerminal { term_id, screen },
                        Err(error) => term_error(term_id, error),
                    })
                }
            }
            FromApp::TermInput { term_id, data } => {
                terminals.with(term_id, |terminal| terminal.input(&data))
            }
            FromApp::TermResize {
                term_id,
                cols,
                rows,
            } => terminals.with(term_id, |terminal| terminal.resize(cols, rows)),
            FromApp::TermAck { term_id, bytes } => {
                if let Some(open) = lock(&terminals.open).get(&term_id) {
                    open.terminal.ack(bytes);
                }
                None
            }
            FromApp::TermClose { term_id } => terminals
                .close(term_id, None)
                .then_some(Task::HideTerminal { term_id }),
            FromApp::Ping { id } => Some(Task::Send(ToApp::Pong { id })),
        };
        if let Some(task) = task {
            tasks.send(task).await?;
        }
    }
}

/// The program of a terminal, in the folder of its session. An error is for the user to read.
fn shell(
    app: &App,
    mode: Mode,
    session_id: Option<String>,
    button: Option<&Button>,
) -> Result<(CommandBuilder, Option<Arc<Place>>), String> {
    if app.client {
        return Err(http::ONLY_CONTROLS.to_owned());
    }
    let mut command = mode.command();
    let mut place = None;
    if let Some(id) = session_id {
        let session = app.agents.session(&id).ok_or("unknown session")?;
        let folder = session.folder.ok_or("this session has no folder")?;
        if !Path::new(&folder).is_dir() {
            return Err("the folder of this session does not exist any more".to_owned());
        }
        let noted = app.agents.in_use.terminal(Path::new(&folder));
        place = Some(noted.ok_or("ADE is deleting the folder of this session")?);
        let folder = button.map_or(Path::new(&folder), |button| &button.top);
        command.env("PWD", folder);
        command.cwd(folder);
        if let Some(button) = button {
            command.env(project_commands::PROJECT, &button.project);
        }
    }
    Ok((command, place))
}

fn term_error(term_id: u32, message: impl Into<String>) -> Task {
    Task::Send(ToApp::term_error(term_id, message))
}

/// Starts a sign-in, which reports to `tasks`. An error is for the user to read.
fn open_sign_in(
    app: &Arc<App>,
    tasks: &mpsc::Sender<Task>,
    terminals: &Arc<Terminals>,
    agent: &str,
) -> Result<OpenSignIn, String> {
    if app.agents.program(agent).is_none() {
        return Err(format!("this server has no agent \"{agent}\""));
    }
    let claim = app
        .agents
        .claim(agent)
        .ok_or("a sign-in for this agent is already open")?;
    let (commands, queue) = mpsc::channel(16);
    let open = OpenSignIn {
        commands,
        _closing: claim.closing.clone().drop_guard(),
    };
    let sign_in = SignIn::new(
        Arc::clone(&app.agents),
        claim,
        queue,
        tasks.clone(),
        Arc::downgrade(terminals),
    );
    // Tracked, so that the server waits for its programs to end.
    app.tasks.spawn(sign_in.run());
    Ok(open)
}

/// Passes a command to an open sign-in. False when there is none.
fn tell(sign_ins: &HashMap<String, OpenSignIn>, agent: &str, command: signin::Command) -> bool {
    sign_ins
        .get(agent)
        .is_some_and(|open| open.commands.try_send(command).is_ok())
}

/// Queues a prompt now, so that prompts keep their order, and reports a failure later.
fn prompt(
    app: &Arc<App>,
    tasks: &mpsc::Sender<Task>,
    session_id: String,
    said: Said,
) -> Result<()> {
    let row_id = format!("user-{}", crate::random_hex::<8>()?);
    let message = EventBody::User {
        row_id,
        text: said.text,
        images: said.images,
        files: said.files,
        named: said.named,
        comments: said.comments,
        from: said.from,
        outside: said.outside,
    };
    let queued = app.store.append(&session_id, vec![message]);
    let tasks = tasks.clone();
    app.tasks.spawn(async move {
        let result = match queued {
            Ok(answer) => answer
                .await
                .unwrap_or_else(|_| Err("the server is stopping".into())),
            Err(error) => Err(error.to_string()),
        };
        if let Err(message) = result {
            // The socket may have closed since. Then there is nobody to tell.
            let error = ToApp::session_error(session_id, message);
            let _ = tasks.send(Task::Send(error)).await;
        }
    });
    Ok(())
}

/// Passes a command to the agent of a session now, so that commands keep their order, and
/// reports a refusal later.
fn ask_agent(
    app: &Arc<App>,
    tasks: &mpsc::Sender<Task>,
    session_id: String,
    command: impl FnOnce(Reply) -> Command,
) {
    let (reply, answer) = oneshot::channel();
    let sent = app.agents.send(&session_id, command(reply));
    let tasks = tasks.clone();
    app.tasks.spawn(async move {
        let result = match sent {
            Ok(()) => answer
                .await
                .unwrap_or_else(|_| Err("the server is stopping".into())),
            Err(error) => Err(error.to_string()),
        };
        if let Err(message) = result {
            // The socket may have closed since. Then there is nobody to tell.
            let error = ToApp::session_error(session_id, message);
            let _ = tasks.send(Task::Send(error)).await;
        }
    });
}

// ---- Sending ----

struct Subscription {
    num: i64,
    /// The number of the last event sent.
    sent: i64,
    /// Not yet compared with the database.
    new: bool,
    /// The options that the app knows, or is about to ask for.
    options_rev: u64,
    commands_rev: u64,
    /// What the app knows about the messages that wait, and about the last turn.
    queue: Option<Arc<Queue>>,
    turn: Option<Arc<LastTurn>>,
}

struct Shown {
    screen: Arc<Screen>,
    last_sent: Option<Instant>,
    look_at: Option<Instant>,
    /// The command that the app heard of last.
    runs: Option<String>,
}

struct Sender<'a> {
    sink: &'a mut Sink,
    app: &'a App,
    subscriptions: HashMap<String, Subscription>,
    terminals: BTreeMap<u32, Shown>,
    /// The last `session` message for each session.
    announced: HashMap<String, (Session, Option<Instant>)>,
}

/// When the sending loop must look again without being woken.
enum Next {
    Now,
    At(Instant),
    WhenWoken,
}

impl Next {
    fn sooner(&mut self, other: Instant) {
        match self {
            Self::Now => {}
            Self::At(at) => *at = other.min(*at),
            Self::WhenWoken => *self = Self::At(other),
        }
    }
}

async fn send_loop(
    sink: &mut Sink,
    app: &App,
    mut queue: mpsc::Receiver<Task>,
    output_ready: &Notify,
    kind: Kind<'_>,
) -> Result<()> {
    let is_phone = kind.phone.is_some();
    let is_home = !is_phone && !kind.is_far;
    let mut code = app.code_hosts.changes();
    let mut tools = app.agents.connected.changes();
    let mut market = app.market.changes();
    let mut agents = market.borrow().agents;
    let mut last_uses = app.agents.last_uses.changes();
    let mut variables = app.agents.variables.changes();
    let mut runs = app.terminals.changes();
    let mut shared = app.shared.changes();
    let mut problems = app.problems.changes();
    let mut commits = app.store.sessions();
    let mut sender = Sender {
        sink,
        app,
        subscriptions: HashMap::new(),
        terminals: BTreeMap::new(),
        announced: HashMap::new(),
    };
    let sessions = store::newest_first(&commits.borrow_and_update());
    for session in &sessions {
        let id = session.id.clone();
        sender.announced.insert(id, (session.clone(), None));
    }
    let now = problems.borrow_and_update().clone();
    let ready = ToApp::Ready {
        sessions,
        problems: now,
    };
    send(sender.sink, &ready).await?;

    let mut next = Next::WhenWoken;
    loop {
        let (now, at) = match next {
            Next::Now => (true, None),
            Next::At(at) => (false, Some(at)),
            Next::WhenWoken => (false, None),
        };
        tokio::select! {
            // Commands first, so that a long replay does not delay them.
            biased;
            Some(task) = queue.recv() => {
                if sender.handle(task).await?.is_break() {
                    // Nothing new to look for. Keep the time that was already set.
                    continue;
                }
            }
            () = std::future::ready(()), if now => {}
            () = output_ready.notified() => {}
            changed = commits.changed() => changed?,
            // Phones have no business with them.
            changed = variables.changed(), if !is_phone => {
                changed?;
                send(sender.sink, &ToApp::Variables).await?;
            }
            changed = runs.changed(), if !is_phone => {
                changed?;
                send(sender.sink, &ToApp::Runs).await?;
            }
            changed = tools.changed(), if !is_phone => {
                changed?;
                send(sender.sink, &ToApp::Tools).await?;
            }
            changed = market.changed(), if !is_phone => {
                changed?;
                let last = std::mem::replace(&mut agents, market.borrow_and_update().agents);
                let message = ToApp::Market { agents: agents != last };
                send(sender.sink, &message).await?;
            }
            changed = last_uses.changed(), if !is_phone => {
                changed?;
                send(sender.sink, &ToApp::Market { agents: true }).await?;
            }
            changed = code.changed(), if is_home => {
                changed?;
                send(sender.sink, &ToApp::Code).await?;
            }
            changed = problems.changed() => {
                changed?;
                let now = problems.borrow_and_update().clone();
                send(sender.sink, &ToApp::Problems { problems: now }).await?;
            }
            // A phone asks for the servers again. It gets less in the answer.
            changed = shared.changed() => {
                changed?;
                send(sender.sink, &ToApp::Shared).await?;
            }
            () = tokio::time::sleep_until(at.unwrap_or_else(Instant::now)), if at.is_some() => {}
        }
        next = Next::WhenWoken;
        // Terminals first: typing must not wait for chat.
        sender.send_terminals(&mut next).await?;
        sender.send_gone(&commits).await?;
        sender.send_events(&mut commits, &mut next).await?;
        sender.send_options(&commits).await?;
        sender.send_turns(&commits, &mut next).await?;
        sender.send_waiting(&commits, &mut next).await?;
        sender.send_sessions(&commits, &mut next).await?;
    }
}

impl Sender<'_> {
    /// Breaks when the task was only a message to send.
    async fn handle(&mut self, task: Task) -> Result<ControlFlow<()>> {
        match task {
            Task::Send(message) => {
                send(self.sink, &message).await?;
                return Ok(ControlFlow::Break(()));
            }
            Task::KeepAlive => {
                self.sink.send(Message::Ping(Default::default())).await?;
                return Ok(ControlFlow::Break(()));
            }
            Task::Subscribe { session_id, after } => {
                let sessions = self.app.store.sessions();
                let known = sessions.borrow().get(&session_id).cloned();
                match known {
                    Some(entry) => {
                        let subscription = Subscription {
                            num: entry.num,
                            sent: after,
                            new: true,
                            // The app may have asked before the agent said anything, so it
                            // hears once about what was said before this.
                            options_rev: 0,
                            commands_rev: 0,
                            queue: None,
                            turn: None,
                        };
                        self.subscriptions.insert(session_id, subscription);
                    }
                    None => {
                        let error = ToApp::session_error(session_id, "unknown session");
                        send(self.sink, &error).await?;
                    }
                }
            }
            Task::Unsubscribe { session_id } => {
                self.subscriptions.remove(&session_id);
            }
            Task::ShowTerminal { term_id, screen } => {
                let shown = Shown {
                    screen,
                    last_sent: None,
                    look_at: None,
                    runs: None,
                };
                self.terminals.insert(term_id, shown);
            }
            Task::HideTerminal { term_id } => {
                self.terminals.remove(&term_id);
            }
            Task::EndTerminal { term_id, screen } => {
                let shown = self.terminals.get(&term_id);
                if shown.is_some_and(|shown| Arc::ptr_eq(&shown.screen, &screen)) {
                    self.terminals.remove(&term_id);
                    send(self.sink, &ToApp::TermExit { term_id, code: 1 }).await?;
                }
            }
        }
        Ok(ControlFlow::Continue(()))
    }

    async fn send_terminals(&mut self, next: &mut Next) -> Result<()> {
        let mut exited = Vec::new();
        for (&term_id, shown) in &mut self.terminals {
            match shown.look_at {
                Some(at) if at <= Instant::now() => {
                    shown.look_at = None;
                    let command = shown.screen.in_front();
                    if command != shown.runs {
                        shown.runs.clone_from(&command);
                        send(self.sink, &ToApp::TermRuns { term_id, command }).await?;
                    }
                }
                Some(at) => next.sooner(at),
                None => {}
            }
            let pause_ends = shown.last_sent.map(|at| at + TERMINAL_PAUSE);
            let now = Instant::now();
            match shown.screen.take(pause_ends.is_none_or(|at| at <= now)) {
                Output::Nothing => {}
                Output::Waiting => next.sooner(pause_ends.unwrap_or(now)),
                Output::Bytes(bytes) => {
                    let mut message = Vec::with_capacity(4 + bytes.len());
                    message.extend_from_slice(&term_id.to_le_bytes());
                    message.extend_from_slice(&bytes);
                    self.sink.send(Message::Binary(message.into())).await?;
                    shown.last_sent = Some(Instant::now());
                    let look_at = Instant::now() + LOOK_PAUSE;
                    next.sooner(*shown.look_at.get_or_insert(look_at));
                    // More may have arrived during the send, or the program may have ended.
                    next.sooner(Instant::now() + TERMINAL_PAUSE);
                }
                Output::Exited(code) => exited.push((term_id, code)),
            }
        }
        for (term_id, code) in exited {
            self.terminals.remove(&term_id);
            send(self.sink, &ToApp::TermExit { term_id, code }).await?;
        }
        Ok(())
    }

    /// Sends one message of events for each session that has new ones.
    async fn send_events(
        &mut self,
        commits: &mut tokio::sync::watch::Receiver<store::Sessions>,
        next: &mut Next,
    ) -> Result<()> {
        let mut behind = Vec::new();
        {
            let committed = commits.borrow_and_update();
            for (id, subscription) in &self.subscriptions {
                let newest = committed.get(id).map_or(0, |e| e.session.last_seq);
                if subscription.new || newest > subscription.sent {
                    behind.push(id.clone());
                }
            }
        }
        for id in behind {
            let Some(subscription) = self.subscriptions.get_mut(&id) else {
                continue;
            };
            let (num, sent) = (subscription.num, subscription.sent);
            let pulled = self
                .app
                .store
                .read(move |conn| store::pull(conn, num, sent))
                .await
                .inspect_err(|error| log(format_args!("cannot read events of {id}: {error:#}")))?;
            subscription.new = false;
            match pulled {
                Pull::UpToDate => {}
                Pull::Events { json, last, more } => {
                    subscription.sent = last;
                    let id = serde_json::to_string(&id)?;
                    let message =
                        format!(r#"{{"type":"events","sessionId":{id},"events":{json}}}"#);
                    self.sink.send(Message::Text(message.into())).await?;
                    if more {
                        *next = Next::Now;
                    }
                }
                Pull::Reset { seq } => {
                    self.subscriptions.remove(&id);
                    let reset = ToApp::Reset {
                        session_id: id,
                        seq,
                    };
                    send(self.sink, &reset).await?;
                }
            }
        }
        Ok(())
    }

    /// Tells the app when it must ask for the options or the commands of a session again.
    async fn send_options(
        &mut self,
        commits: &tokio::sync::watch::Receiver<store::Sessions>,
    ) -> Result<()> {
        let mut changed = Vec::new();
        for (id, subscription) in &mut self.subscriptions {
            let (options, commands) = commits
                .borrow()
                .get(id)
                .map_or((0, 0), |e| (e.options_rev, e.commands_rev));
            if std::mem::replace(&mut subscription.options_rev, options) != options {
                changed.push(ToApp::Options {
                    session_id: id.clone(),
                });
            }
            if std::mem::replace(&mut subscription.commands_rev, commands) != commands {
                changed.push(ToApp::Commands {
                    session_id: id.clone(),
                });
            }
        }
        for message in changed {
            send(self.sink, &message).await?;
        }
        Ok(())
    }

    /// Sends each turn that has started, ended or changed.
    async fn send_turns(
        &mut self,
        commits: &tokio::sync::watch::Receiver<store::Sessions>,
        next: &mut Next,
    ) -> Result<()> {
        let mut changed = Vec::new();
        for (id, subscription) in &mut self.subscriptions {
            let committed = commits.borrow();
            let Some(entry) = committed.get(id) else {
                continue;
            };
            let Some(last) = &entry.turn else {
                continue;
            };
            let known = subscription.turn.as_ref();
            if known.is_some_and(|known| Arc::ptr_eq(known, last)) {
                continue;
            }
            // Its rows go first.
            if entry.session.last_seq > subscription.sent {
                *next = Next::Now;
                continue;
            }
            let known = subscription.turn.replace(Arc::clone(last));
            changed.push((id.clone(), entry.num, known, Arc::clone(last)));
        }
        for (session_id, num, known, last) in changed {
            let from = known.as_ref().map_or(last.num, |known| known.num);
            let turns = if from == last.num {
                vec![Arc::unwrap_or_clone(last)]
            } else {
                // Several turns can pass while the app is slow.
                let read = self
                    .app
                    .store
                    .read(move |conn| turns::read(conn, num, Some(from)));
                read.await?
            };
            for LastTurn { num, turn, .. } in turns {
                if known
                    .as_ref()
                    .is_some_and(|k| k.num == num && k.turn == turn)
                {
                    continue;
                }
                let session_id = session_id.clone();
                send(self.sink, &ToApp::Turn { session_id, turn }).await?;
            }
        }
        Ok(())
    }

    /// Sends the messages that wait, after each change and after a subscription.
    async fn send_waiting(
        &mut self,
        commits: &tokio::sync::watch::Receiver<store::Sessions>,
        next: &mut Next,
    ) -> Result<()> {
        let mut changed = Vec::new();
        for (id, subscription) in &mut self.subscriptions {
            let committed = commits.borrow();
            let Some(entry) = committed.get(id).filter(|entry| entry.session.live) else {
                continue;
            };
            let known = subscription.queue.as_ref();
            if known.is_some_and(|known| Arc::ptr_eq(known, &entry.queue)) {
                continue;
            }
            // A message that is in the chat now must not seem lost in between.
            if entry.session.last_seq > subscription.sent {
                *next = Next::Now;
                continue;
            }
            subscription.queue = Some(Arc::clone(&entry.queue));
            changed.push((id.clone(), Arc::clone(&entry.queue)));
        }
        for (session_id, queue) in changed {
            let waiting = ToApp::Waiting {
                session_id,
                paused: queue.paused,
                messages: queue.messages.clone(),
            };
            send(self.sink, &waiting).await?;
        }
        Ok(())
    }

    /// Before anything else about sessions, so that nobody asks for one that is deleted.
    async fn send_gone(
        &mut self,
        commits: &tokio::sync::watch::Receiver<store::Sessions>,
    ) -> Result<()> {
        let gone: Vec<_> = {
            let there = commits.borrow();
            let known = self.announced.keys();
            known
                .filter(|id| !there.contains_key(*id))
                .cloned()
                .collect()
        };
        if gone.is_empty() {
            return Ok(());
        }
        for id in &gone {
            self.announced.remove(id);
            self.subscriptions.remove(id);
        }
        send(self.sink, &ToApp::Gone { session_ids: gone }).await
    }

    async fn send_sessions(
        &mut self,
        commits: &tokio::sync::watch::Receiver<store::Sessions>,
        next: &mut Next,
    ) -> Result<()> {
        let now = Instant::now();
        let mut changed = Vec::new();
        for (id, entry) in commits.borrow().iter() {
            let Some((last, at)) = self.announced.get_mut(id) else {
                let session = entry.session.clone();
                self.announced
                    .insert(id.clone(), (session.clone(), Some(now)));
                changed.push(session);
                continue;
            };
            if *last == entry.session {
                continue;
            }
            match at.map(|at| at + SESSION_PAUSE) {
                Some(due) if due > now => next.sooner(due),
                _ => {
                    *last = entry.session.clone();
                    *at = Some(now);
                    changed.push(entry.session.clone());
                }
            }
        }
        for session in changed {
            let session = Box::new(session);
            send(self.sink, &ToApp::Session { session }).await?;
        }
        Ok(())
    }
}
