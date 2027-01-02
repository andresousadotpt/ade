//! One session with a real agent: starts the agent when it is needed, and runs the turns.
//!
//! One task looks after each session, so everything here happens in order. The task stays when
//! the agent ends, and starts it again for the next message.
//!
//! A message that arrives while the agent works waits in the queue. Only a turn that ended well
//! leads to the next one. Everything else pauses the queue, until the user acts.

mod prepare;
mod requests;

pub use prepare::cleans_up;
pub use requests::{
    Approval, MAX_PROPOSED, MAX_REQUEST_TITLE, News, NotTaken, SecretAnswer, Taken, shown_id,
};

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde_json::value::RawValue;
use serde_json::{Value, json};
use tokio::sync::{Notify, OwnedSemaphorePermit, mpsc};
use tokio::time::Instant;

use crate::acp::{self, Broken, Message, Settings, Steered, ToolContent, Update};
use crate::agents::{Agents, BUSY, Command, FULL, First, Then, lock, short_title};
use crate::back::{self, Back, Point};
use crate::comments;
use crate::connected::{Entry, Who};
use crate::describe::visible_line;
use crate::helpers;
use crate::last_use::How;
use crate::mcp::{self, Access};
use crate::mentions::{self, Part};
use crate::model::{
    Action, AgentCommand, Allowed, Author, Environment, EventBody, Level, OptionKind, Permission,
    Queue, Queued, Said, Session, When,
};
use crate::options::{self, Category, Chosen, Offer};
use crate::outside::CodeRef;
use crate::process::{Errors, Process};
use crate::processes::{self, Runs};
use crate::questions;
use crate::restart::{self, Why};
use crate::store::{self, Abilities, Cut, Got, Options, Reached, Saved, Stage, Work, now_ms};
use crate::transcript::{Closed, Thinking, TooMuch, Transcript, no_answer, no_reply};
use crate::usage::Meter;
use crate::variables::Kind;
use crate::{log, named, news, project, schedules, setups, side};
use requests::{FromLink, Requests};

/// How long an agent may take to start, and to answer everything except a prompt.
const SETUP_TIME: Duration = Duration::from_secs(60);
/// How long an agent may take to stop a turn. Then its process ends.
const STOP_TIME: Duration = Duration::from_secs(10);
/// Text that arrives outside a turn is closed when no more comes for this long.
const PAUSE: Duration = Duration::from_millis(500);
/// An agent and this server that end within this time got the same signal.
const AT_ONCE: Duration = Duration::from_millis(300);
/// How often a session looks whether the files of its folder are back.
const LOOK_AGAIN: Duration = Duration::from_millis(50);
/// How much may wait for the disk before the server stops reading from the agent.
const MAX_UNSAVED: usize = 64;
const MAX_UNSAVED_BYTES: usize = 8 * 1024 * 1024;
const MAX_ERROR: usize = 500;
/// How many messages can wait.
const MAX_WAITING: usize = 20;

const NOT_WAITING: &str = "This message does not wait any more";

/// A message on its way into the turn that runs.
struct Steering {
    request: i64,
    /// Its id in the queue.
    message: String,
}

/// The agent of a session, ready for prompts.
struct Agent {
    process: Process,
    /// Says that it runs.
    _runs: Runs,
    /// Lets it use ADE's tools. Nothing when it does not take tools.
    access: Option<Access>,
    /// The apps whose tools it got.
    apps: Vec<Entry>,
    /// Its own id of the session.
    session: String,
    last_id: i64,
    /// The mode that it last reported.
    mode: Option<String>,
    /// The setting that holds the mode, if the agent has one.
    mode_option: Option<String>,
    /// What can be chosen, with the values that it uses now.
    offers: Vec<Offer>,
    /// It can read a message in the middle of a turn.
    steers: bool,
    sees_images: bool,
    /// It can begin a new session at a point of an earlier one.
    forks: bool,
    /// It started when the session had text that other people wrote, so nothing is left of what
    /// the user allowed before.
    guarded: bool,
    /// It is in the mode that asks, and has to stay there.
    asks: bool,
}

/// Why a turn ended.
enum End {
    /// The agent gave this reason.
    Reason(String),
    /// The agent answered with an error. It still runs.
    Refused(acp::RpcError),
    /// The agent did not accept a choice of the user. It still runs, but got no message.
    NotAccepted(String),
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
    /// The calls of the agent.
    calls: mpsc::Receiver<Command>,
    idle: Arc<Mutex<Option<std::time::Instant>>>,
    agent: Option<Agent>,
    transcript: Transcript,
    /// For the transcript that comes with the first message.
    thinking: Thinking,
    unsaved: VecDeque<(usize, Saved)>,
    /// The agent's own id of a new session, until it is saved.
    remember: Option<String>,
    /// The agent has done something in its session. Before that, many agents have nothing on disk
    /// that they could continue.
    worked: bool,
    /// What the agent said that it used since the last turn ended.
    meter: Meter,
    /// The next start of the agent is for a message that waited for a sign-in.
    after_sign_in: bool,
    /// The agent is making or continuing its session, and has no work yet.
    connecting: bool,
    /// The agent rests, and gets the user's choices.
    applying: bool,
    /// What the user asked for during that time. It follows right after.
    later: VecDeque<Command>,
    /// The messages that wait.
    queue: Queue,
    /// The queue on disk is older than this one.
    queue_changed: bool,
    steering: Option<Steering>,
    /// The agent said that no turn runs, so a message must not go into the turn until there is a
    /// sign of one.
    hold: bool,
    /// The user stopped this turn.
    user_stops: bool,
    /// The last turn went wrong, so nothing may start by itself.
    halted: bool,
    /// The turn goes on after a restart of the server, for so many times in a row.
    tries: Option<u32>,
    /// The commit of the last message says that the agent gets it.
    sends: bool,
    /// The agent must not start before this.
    start: Option<Instant>,
    /// Kept for the agent that starts next.
    room: Option<OwnedSemaphorePermit>,
    /// A message should go at once, but the agent was not ready yet.
    hurried: bool,
    /// What the agent asked ADE for.
    requests: Requests,
    /// What an agent of another server wants done here. Without it, nothing may start in a session
    /// that a link uses.
    from_link: Option<FromLink>,
    /// A text that other people wrote comes with the next commit, and belongs to this.
    /// What it belongs to can be unknown.
    guard: Option<Option<CodeRef>>,
    /// The session that this one is the side chat of.
    main: Option<String>,
    /// What was said there since the last question. It goes with the next one.
    told: Option<String>,
    /// The last event in it, until the agent has answered.
    told_to: Option<i64>,
    /// What the user chose there, as it was taken over the last time.
    main_chosen: Chosen,
    /// The user knows that this turn wanted something that a side chat may not.
    told_refused: bool,
    /// What the user chose, such as the model.
    chosen: Chosen,
    /// Empty while the commands for the new copy still have to run. Then what the agent hears of them.
    prepare: Option<String>,
    /// The user went back to an earlier message, and the agent has not heard of it.
    back: Option<Back>,
    /// The last point that the agent named, when nothing came after it.
    point: Option<String>,
    /// The commands that the agent announced last, since this started.
    announced: Option<Vec<AgentCommand>>,
    /// The title that the agent gave last, since this started.
    named: Option<String>,
    /// Says that it is time to look at the files again.
    look: Arc<Notify>,
}

impl Conversation {
    pub fn new(
        agents: Arc<Agents>,
        id: String,
        commands: mpsc::Receiver<Command>,
        calls: mpsc::Receiver<Command>,
        idle: Arc<Mutex<Option<std::time::Instant>>>,
        look: Arc<Notify>,
        thinking: Thinking,
    ) -> Self {
        let session = agents.session(&id);
        let main = session.filter(|session| session.side);
        Self {
            main: main.and_then(|session| session.asker),
            told: None,
            told_to: None,
            main_chosen: Chosen::new(),
            told_refused: false,
            agents,
            id,
            commands,
            calls,
            idle,
            agent: None,
            announced: None,
            named: None,
            transcript: Transcript::default(),
            thinking,
            unsaved: VecDeque::new(),
            remember: None,
            worked: false,
            meter: Meter::default(),
            after_sign_in: false,
            connecting: false,
            applying: false,
            later: VecDeque::new(),
            queue: Queue::default(),
            queue_changed: false,
            steering: None,
            hold: false,
            user_stops: false,
            halted: false,
            tries: None,
            sends: false,
            start: None,
            room: None,
            hurried: false,
            requests: Requests::default(),
            from_link: None,
            guard: None,
            chosen: Chosen::new(),
            prepare: None,
            back: None,
            point: None,
            look,
        }
    }

    pub async fn run(mut self, first: Option<First>) {
        match self.live().await {
            Some(live) => {
                self.main_chosen.clone_from(&live.chosen);
                self.chosen = live.chosen;
                self.prepare = live.prepare;
                self.back = live.back;
            }
            None => log(format_args!("{}: cannot read its settings", self.id)),
        }
        if let Some(entry) = self.agents.store.sessions().borrow().get(&self.id) {
            self.queue = Queue::clone(&entry.queue);
        }
        if self.is_linked() {
            // From before the last start. The link does not know of it any more.
            self.pause();
            self.save();
        }
        if let Some(first) = first
            && self.begin(first).await.is_err()
        {
            return;
        }
        loop {
            let resting = self.agent.is_some()
                && !self.transcript.has_open_asks()
                && !self.transcript.is_compacting();
            *lock(&self.idle) = resting.then(std::time::Instant::now);
            let until = self
                .transcript
                .waits_for_more()
                .then(|| Instant::now() + PAUSE);
            let next = match self.later.pop_front() {
                Some(command) => Ok(Next::Command(command)),
                // What the user does now goes first, such as a stop.
                None if self.has_due() && !self.agents.stop.is_cancelled() => {
                    match self.commands.try_recv() {
                        Ok(command) => Ok(Next::Command(command)),
                        Err(_) => {
                            *lock(&self.idle) = None;
                            match self.send_waiting().await {
                                Ok(()) => continue,
                                Err(end) => Err(end),
                            }
                        }
                    }
                }
                None => self.next(until).await,
            };
            let result = match next {
                // Messages that were sent before this one are about to go.
                Ok(Next::Command(command @ Command::Prompt { .. })) if self.has_due() => {
                    self.obey(command).await
                }
                Ok(Next::Command(Command::Prompt {
                    said,
                    received,
                    reply,
                    ..
                })) => {
                    *lock(&self.idle) = None;
                    let accepted = self.accept(&said).await;
                    let start = accepted.is_ok();
                    // The app may have gone. The text is saved either way.
                    let _ = reply.send(accepted);
                    if start {
                        self.turn(&said, received).await
                    } else {
                        Ok(())
                    }
                }
                Ok(Next::Command(Command::FromOutside {
                    said,
                    received,
                    reply,
                })) => {
                    let accepted = self.accept_news(&said).await;
                    let start = accepted == Ok(true);
                    let _ = reply.send(accepted.map(|_| ()));
                    if start {
                        *lock(&self.idle) = None;
                        self.turn(&said, received).await
                    } else {
                        Ok(())
                    }
                }
                Ok(Next::Command(Command::Begin(first))) => {
                    *lock(&self.idle) = None;
                    // Nothing should be here before the first turn.
                    self.end_agent().await;
                    self.begin(*first).await
                }
                Ok(Next::Command(Command::WaitingNow { id, reply })) => {
                    *lock(&self.idle) = None;
                    let first = self.put_first(&id, When::AfterTurn);
                    let start = first.is_ok();
                    let _ = reply.send(first);
                    if start {
                        self.send_waiting().await
                    } else {
                        Ok(())
                    }
                }
                Ok(Next::Command(Command::Retry { received, reply })) => {
                    *lock(&self.idle) = None;
                    let (accepted, said) = match self.accept_again().await {
                        Ok(said) => (Ok(()), Some(said)),
                        Err(problem) => (Err(problem), None),
                    };
                    let _ = reply.send(accepted);
                    match said {
                        Some(said) => {
                            // The user may have signed in without ADE. A process that started
                            // before that can still hold the old state.
                            self.end_agent().await;
                            self.after_sign_in = true;
                            self.turn(&said, received).await
                        }
                        None => Ok(()),
                    }
                }
                Ok(Next::Command(Command::GoOn { cut, start, reply })) => {
                    *lock(&self.idle) = None;
                    let (accepted, said) =
                        match self.accept_cut(&cut, Why::Restart, cut.tries + 1).await {
                            Ok(said) => (Ok(()), Some(said)),
                            Err(problem) => (Err(problem), None),
                        };
                    let _ = reply.send(accepted);
                    match said {
                        Some(said) => {
                            self.start = Some(start);
                            self.turn(&said, start.into_std()).await
                        }
                        None => Ok(()),
                    }
                }
                Ok(Next::Command(Command::AfterLimit { then, reply })) => {
                    let (accepted, said) = match self.after_limit(then).await {
                        Ok(said) => (Ok(()), said),
                        Err(problem) => (Err(problem), None),
                    };
                    let _ = reply.send(accepted);
                    match said {
                        Some(said) => {
                            *lock(&self.idle) = None;
                            let start = match then {
                                Then::Ended { start, .. } => start,
                                _ => tokio::time::Instant::now(),
                            };
                            self.start = Some(start);
                            let over = self.turn(&said, start.into_std()).await;
                            self.room = None;
                            over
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
                Ok(Next::Command(Command::End { reply })) => {
                    let _ = reply.send(if self.transcript.has_open_asks() {
                        Err(BUSY.to_owned())
                    } else {
                        self.end_agent().await;
                        Ok(())
                    });
                    Ok(())
                }
                Ok(Next::Command(Command::Settle { reply })) => {
                    let settled = self.settle().await;
                    if settled.is_ok() {
                        // What it still does in the background cannot ask for anything new.
                        self.end_agent().await;
                    }
                    let _ = reply.send(settled);
                    Ok(())
                }
                Ok(Next::Command(Command::GoBack { seen, now, reply })) => {
                    *lock(&self.idle) = None;
                    let _ = reply.send(self.go_back(&seen, now).await);
                    Ok(())
                }
                Ok(Next::Command(Command::CleanUp)) => self.clean_up().await,
                Ok(Next::Command(Command::EndRun { reply })) => {
                    let _ = reply.send(self.end_run().await);
                    Ok(())
                }
                Ok(Next::Command(Command::Guard { reply })) => {
                    let _ = reply.send(self.guard_now().await);
                    Ok(())
                }
                Ok(Next::Command(Command::SetOption {
                    option_id,
                    value,
                    reply,
                })) => {
                    *lock(&self.idle) = None;
                    let chosen = self.choose(option_id, value).await;
                    let apply = chosen.is_ok() && self.agent.is_some();
                    let _ = reply.send(chosen);
                    if apply {
                        self.applying = true;
                        let applied = self.apply_now().await;
                        self.applying = false;
                        applied
                    } else {
                        Ok(())
                    }
                }
                Ok(Next::Command(command)) => self.obey(command).await,
                Ok(Next::Message(message, bytes)) => {
                    let followed = self.follow(message, bytes).await;
                    followed.and_then(|()| self.check_mode())
                }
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
                    self.pause();
                    self.save();
                    // An agent that ends while it rests is nothing to report. The next message
                    // starts it again.
                    if self.transcript.has_open_rows() {
                        self.finish(&end);
                    }
                }
            }
        }
    }

    /// An error is for the user to read.
    fn check(&self, said: &Said) -> Result<(), String> {
        self.only_here()?;
        let agent = self.agent_id();
        if self.agents.program(&agent).is_none() {
            return Err(format!("this server has no agent \"{agent}\""));
        }
        if said.text.trim().is_empty() && said.images.is_empty() && said.files.is_empty() {
            return Err("write a message first".to_owned());
        }
        if let Some(outside) = &said.outside {
            outside.check()?;
        }
        self.check_reader(said.outside.is_some())
    }

    /// Text that other people wrote goes only to agents that ask.
    fn check_reader(&self, outside: bool) -> Result<(), String> {
        if outside || self.is_guarded() {
            return self.agents.may_read(&self.agent_id());
        }
        Ok(())
    }

    /// An error is for the user to read.
    fn only_here(&self) -> Result<(), String> {
        let session = self.agents.session(&self.id);
        match session.and_then(|session| session.link) {
            None => Ok(()),
            Some(link) if link.helper => Err(
                "This agent works for one of another server. You can answer what it asks, and \
                 stop it"
                    .to_owned(),
            ),
            Some(_) => {
                Err("Agents of another server use this session. Nobody here answers".to_owned())
            }
        }
    }

    /// Agents of another server use this session.
    fn is_linked(&self) -> bool {
        let session = self.agents.session(&self.id);
        session.is_some_and(|session| session.link.is_some())
    }

    /// The session has text that other people wrote.
    fn is_guarded(&self) -> bool {
        let session = self.agents.session(&self.id);
        session.is_some_and(|session| session.guarded)
    }

    /// Notes it together with the message, so that no such text is ever there without it.
    fn note_outside(&mut self, said: &Said) {
        if let Some(outside) = &said.outside {
            self.requests.forget_allowed();
            self.transcript.guard();
            self.guard = Some(outside.item.clone());
        }
    }

    /// The same, for such a text that comes without a message, while nothing works.
    async fn guard_now(&mut self) -> Result<(), String> {
        if self.transcript.has_open_asks() || !self.queue.messages.is_empty() {
            return Err(BUSY.to_owned());
        }
        self.requests.forget_allowed();
        self.transcript.guard();
        // It began with other rights, and can still do something in the background.
        self.end_agent().await;
        self.save_now().await?;
        helpers::guard(&self.agents, &self.id).await
    }

    /// Checks that a message can go to the agent, and saves it. The messages that wait follow it.
    async fn accept(&mut self, said: &Said) -> Result<(), String> {
        self.check(said)?;
        self.resume();
        if said.from.is_none() {
            self.tries = Some(0);
        }
        self.note_outside(said);
        self.transcript.user(said);
        self.save_now().await
    }

    /// Something new at a request that somebody watches. It never waits here, and each one comes once.
    /// False when it was there before.
    async fn accept_news(&mut self, said: &Said) -> Result<bool, String> {
        let session = self.agents.session(&self.id);
        let session = session.ok_or("ADE cannot read this session")?;
        if let Some(why) = news::why_not_now(&session) {
            return Err(why.to_owned());
        }
        if !self.queue.messages.is_empty() || self.transcript.has_open_asks() {
            return Err(news::LATER.to_owned());
        }
        if news::has(&self.agents.store, &self.id, said).await? {
            return Ok(false);
        }
        self.check(said)?;
        self.resume();
        self.note_outside(said);
        self.transcript.user(said);
        match self.save_if(true).await {
            // The user was faster, and has ended all that was here.
            Err(problem) if problem == store::GONE => {
                self.transcript = Transcript::default();
                self.transcript.set_thinking(self.thinking.clone());
                self.queue_changed = true;
                Err(news::SETTLED.to_owned())
            }
            saved => saved.map(|()| true),
        }
    }

    /// Finds the message that waits for a sign-in, and saves that it goes to the agent again.
    async fn accept_again(&mut self) -> Result<Said, String> {
        self.only_here()?;
        let num = self.agents.store.session_num(&self.id).unwrap_or_default();
        let refused = self
            .agents
            .store
            .read(move |conn| store::read_refused_message(conn, num))
            .await
            .map_err(|_| "ADE cannot read this session")?;
        let said = refused.ok_or("no message waits for a sign-in")?;
        self.resume();
        self.tries = Some(0);
        self.transcript.begin();
        self.save_now().await?;
        Ok(said)
    }

    /// Does what the user wants after a limit. Gives the message for the turn that goes on, if one does.
    async fn after_limit(&mut self, then: Then) -> Result<Option<Said>, String> {
        let session = self.agents.session(&self.id);
        let limit = session.as_ref().and_then(|session| session.limit);
        if let Then::Ended { until, .. } = then {
            if !limit.is_some_and(|limit| limit.waits && limit.until == Some(until)) {
                return Ok(None);
            }
            return self.after_end_of_limit(until).await;
        }
        let limit = limit.ok_or("this session does not wait for a limit any more")?;
        let waits = match then {
            Then::Rest => Some(false),
            Then::Wait => match limit.until {
                Some(until) if until > now_ms() => Some(true),
                // It ended while the user looked at it.
                Some(_) => None,
                None => return Err("the agent did not say when the limit ends".to_owned()),
            },
            Then::Now | Then::Ended { .. } => None,
        };
        if waits.is_some() {
            let work = Work {
                waits_for_limit: waits,
                ..Work::default()
            };
            return self
                .agents
                .store
                .save_now(&self.id, work)
                .await
                .map(|()| None);
        }
        if self.transcript.has_open_asks() {
            return Err("answer what is open in this session first".to_owned());
        }
        let cut = self.cut_by_limit().await?;
        // The user is there, so the count of what ADE did alone begins again.
        self.accept_cut(&cut, Why::Limit, 0).await.map(Some)
    }

    /// The session goes on by itself now. `BUSY` and `FULL` mean that it can later.
    async fn after_end_of_limit(&mut self, until: i64) -> Result<Option<Said>, String> {
        if self.transcript.has_open_asks() {
            return Err(BUSY.to_owned());
        }
        if self.agent.is_none() {
            let room = self.agents.room().await;
            self.room = Some(room.ok_or(FULL)?);
        }
        let said = self.end_of_limit(until).await;
        if !matches!(said, Ok(Some(_))) {
            self.room = None;
        }
        said
    }

    async fn end_of_limit(&mut self, until: i64) -> Result<Option<Said>, String> {
        // From here on, nobody else can let it go on. The user may have been faster.
        let work = Work {
            waits_for_limit: Some(false),
            while_waits: Some(until),
            ..Work::default()
        };
        match self.agents.store.save_now(&self.id, work).await {
            Err(problem) if problem == store::GONE => return Ok(None),
            saved => saved?,
        }
        let cut = self.cut_by_limit().await?;
        // As after a restart: nobody may be looking.
        self.requests.forget_allowed();
        self.transcript.goes_on_alone();
        self.accept_cut(&cut, Why::Limit, cut.tries + 1)
            .await
            .map(Some)
    }

    async fn cut_by_limit(&self) -> Result<Cut, String> {
        let cut = self.agents.store.cut_now(&self.id).await;
        let cut = cut.map_err(|_| "ADE cannot read this session")?;
        Ok(cut.ok_or("its agent cannot go on with this turn. Send a message")?)
    }

    /// Saves that a turn goes on which the end of the last server or a limit cut off.
    async fn accept_cut(&mut self, cut: &Cut, why: Why, tries: u32) -> Result<Said, String> {
        self.only_here()?;
        self.check_reader(false)?;
        let said = if cut.got == Got::Yes {
            restart::message(why)
        } else {
            let num = self.agents.store.session_num(&self.id).unwrap_or_default();
            let last = self
                .agents
                .store
                .read(move |conn| store::read_unheard(conn, num));
            let last = last.await.map_err(|_| "ADE cannot read this session")?;
            let last = last.ok_or("there is no message to send again")?;
            match cut.got {
                // That is how it went on the last time.
                Got::Maybe if why == Why::Limit && last.from == Some(Author::Ade) => last,
                Got::Maybe => restart::message_with(why, last),
                _ => last,
            }
        };
        if self.queue.on_its_way.take().is_some() {
            // Nobody knows whether the agent has it. So what waits stays paused, and the user decides.
            self.queue_changed = true;
            self.halted = false;
        } else {
            self.resume();
        }
        self.tries = Some(tries);
        if cut.got != Got::No {
            self.transcript.user(&said);
        } else {
            let text = restart::sent_again(why).to_owned();
            self.transcript.notice(Level::Info, text);
            self.transcript.begin();
        }
        self.save_now().await?;
        Ok(said)
    }

    /// Lets the agents that started before this one have their time.
    async fn wait_for_start(&mut self) -> Result<(), End> {
        let Some(start) = self.start.take() else {
            return Ok(());
        };
        loop {
            match self.next(Some(start)).await? {
                Next::TimeIsUp => return Ok(()),
                Next::Command(Command::Stop) => {
                    self.stop_early();
                    return Err(End::Stopped);
                }
                Next::Command(command) => self.obey(command).await?,
                Next::Message(message, bytes) => self.follow(message, bytes).await?,
            }
        }
    }

    /// Another session puts the files of this folder back. Nobody may write into them until then.
    async fn wait_for_files(&mut self) -> Result<(), End> {
        let session = self.agents.session(&self.id);
        let folder = session.and_then(|session| session.folder);
        let Some(folder) = folder.map(PathBuf::from) else {
            return Ok(());
        };
        while self.agents.in_use.goes_back(&folder) {
            self.start = Some(Instant::now() + LOOK_AGAIN);
            self.wait_for_start().await?;
        }
        Ok(())
    }

    // ---- Messages that wait ----

    /// The next message may start a turn now.
    fn has_due(&self) -> bool {
        !self.queue.paused
            && !self.queue.messages.is_empty()
            && !self.transcript.has_open_asks()
            && (!self.is_linked() || self.may_work_for_link())
    }

    /// The link that wanted this is still there, and that agent waits for it.
    fn may_work_for_link(&self) -> bool {
        let from = self.from_link.as_ref();
        from.is_some_and(|from| !from.end.is_cancelled())
    }

    /// Nothing starts by itself any more.
    fn pause(&mut self) {
        if (self.is_linked() || self.main.is_some()) && !self.queue.messages.is_empty() {
            // Nobody here can go on with it, and no app shows what waits in a side chat.
            self.queue.messages.clear();
            self.queue_changed = true;
        }
        if !self.queue.paused && !self.queue.messages.is_empty() {
            self.queue.paused = true;
            self.queue_changed = true;
        }
    }

    fn resume(&mut self) {
        self.queue_changed |= self.queue.paused;
        self.queue.paused = false;
        self.halted = false;
    }

    /// Lets a message wait. What the user sends by hand after a pause goes first.
    async fn wait(&mut self, said: Said, when: When) -> Result<(), String> {
        self.check(&said)?;
        if self.queue.messages.len() >= MAX_WAITING {
            return Err(format!("{MAX_WAITING} messages already wait"));
        }
        self.note_outside(&said);
        // The agent has to start again before it reads such a text.
        let when = match said.outside {
            Some(_) => When::AfterTurn,
            None => when,
        };
        let before = self.queue.clone();
        let message = Queued {
            id: crate::random_id(),
            text: said.text,
            images: said.images,
            files: said.files,
            named: said.named,
            comments: said.comments,
            when,
            from: said.from,
            outside: said.outside,
        };
        let position = if self.queue.paused {
            0
        } else {
            self.queue.messages.len()
        };
        if message.from.is_none() {
            self.tries = Some(0);
        }
        self.queue.messages.insert(position, message);
        self.queue.paused = false;
        self.halted = false;
        self.queue_changed = true;
        let saved = self.save_now().await;
        if saved.is_err() {
            self.queue = before;
        }
        saved
    }

    fn take_out(&mut self, id: &str) -> Option<Queued> {
        let messages = &mut self.queue.messages;
        let position = messages.iter().position(|message| message.id == id)?;
        self.queue_changed = true;
        let message = messages.remove(position);
        // There is nothing left to go on with.
        self.queue.paused &= !self.queue.messages.is_empty();
        Some(message)
    }

    fn is_steering(&self, id: &str) -> bool {
        self.steering
            .as_ref()
            .is_some_and(|steering| steering.message == id)
    }

    fn put_first(&mut self, id: &str, when: When) -> Result<(), String> {
        let message = self.take_out(id).ok_or(NOT_WAITING)?;
        self.queue.messages.insert(0, Queued { when, ..message });
        self.queue.paused = false;
        self.tries = Some(0);
        Ok(())
    }

    /// Starts a turn with the first message that waits.
    async fn send_waiting(&mut self) -> Result<(), End> {
        let Some(next) = self.queue.messages.first().cloned() else {
            return Ok(());
        };
        let said = Said::from(next);
        // The agent can have changed since the user wrote it.
        if let Err(problem) = self.check_reader(said.outside.is_some()) {
            self.pause();
            self.transcript.notice(Level::Error, problem);
            self.save();
            return Ok(());
        }
        let before = self.queue.clone();
        self.queue.messages.remove(0);
        self.queue_changed = true;
        // One commit, so that it is never in both places, or in none.
        self.transcript.user(&said);
        if let Err(problem) = self.save_now().await {
            log(format_args!("{}: cannot send: {problem}", self.id));
            self.queue = before;
            self.queue.paused = true;
            return Ok(());
        }
        self.turn(&said, std::time::Instant::now()).await
    }

    /// Passes the next message into the turn that runs, if there is one for that.
    async fn steer(&mut self) -> Result<(), End> {
        if self.hold || self.steering.is_some() || self.queue.paused || !self.agent()?.steers {
            return Ok(());
        }
        let messages = &self.queue.messages;
        let fits = |m: &&Queued| m.when == When::NextStep && m.outside.is_none();
        let Some(next) = messages.iter().find(fits) else {
            return Ok(());
        };
        let message = next.id.clone();
        let said = Said::from(next.clone());
        let Ok(prompt) = self.blocks(&said).await else {
            self.wait_for_end(&message);
            return Ok(());
        };
        let params = json!({
            "sessionId": self.agent()?.session,
            "prompt": prompt,
            // Without this, a message that comes too late would start a turn on its own.
            "_meta": { "steering": { "idleBehavior": "promptRequired" } },
        });
        // First, so that it doesn't go again by itself after a crash.
        self.queue.on_its_way = Some(message.clone());
        self.queue_changed = true;
        self.save();
        self.all_saved().await?;
        let request = self.request("_session/steering", params)?;
        self.steering = Some(Steering { request, message });
        Ok(())
    }

    fn wait_for_end(&mut self, id: &str) {
        for message in &mut self.queue.messages {
            if message.id == id {
                message.when = When::AfterTurn;
                self.queue_changed = true;
            }
        }
        self.save();
    }

    /// Handles what the agent says about a message that was passed into the turn.
    fn steered(&mut self, answer: Result<Box<RawValue>, acp::RpcError>) {
        let Some(Steering { message, .. }) = self.steering.take() else {
            return;
        };
        self.queue.on_its_way = None;
        self.queue_changed = true;
        let outcome = answer.ok().and_then(|answer| read::<Steered>(&answer).ok());
        match outcome.as_ref().map(|steered| steered.outcome.as_str()) {
            Some("injected" | "startedNewTurn") => {
                if let Some(message) = self.take_out(&message) {
                    self.transcript.say(&message.into());
                    self.save();
                }
            }
            Some("promptRequired") => {
                self.hold = true;
                self.save();
            }
            _ => self.wait_for_end(&message),
        }
    }

    /// The message as the agent gets it.
    async fn blocks(&mut self, said: &Said) -> Result<Value, End> {
        let sees_images = self.agent()?.sees_images;
        let mut blocks = Vec::new();
        let folder = self.agents.session(&self.id).and_then(|s| s.folder);
        let folder = PathBuf::from(folder.unwrap_or_default());
        let names: Vec<_> = said.named.iter().map(|one| one.text.as_str()).collect();
        for part in mentions::parts(&said.text, &said.files, &names) {
            match part {
                // Some agents refuse a text without words.
                Part::Text(text) if text.trim().is_empty() => {}
                Part::Text(text) => blocks.push(json!({ "type": "text", "text": text })),
                Part::File(path) => blocks.push(mentions::link(&folder, path)),
            }
        }
        if let Some(text) = named::for_agent(&said.named) {
            blocks.push(json!({ "type": "text", "text": text }));
        }
        for image in &said.images {
            blocks.push(if sees_images {
                let block = self.agents.images.for_agent(image).await;
                block.map_err(|error| {
                    let name = &image.name;
                    End::NotAccepted(format!("ADE cannot read the image \"{name}\": {error}"))
                })?
            } else {
                let path = self.agents.images.path(image);
                let text = format!("The user added an image: {}", path.display());
                json!({ "type": "text", "text": text })
            });
            if let Some(text) = comments::for_agent(image, &said.comments) {
                blocks.push(json!({ "type": "text", "text": text }));
            }
        }
        let session = self.agents.session(&self.id);
        if let Some(run) = session.as_ref().and_then(Session::alone)
            && said.from.is_none()
        {
            let can_finish = self.agent()?.access.is_some();
            let text = schedules::for_agent(run, can_finish);
            blocks.push(json!({ "type": "text", "text": text }));
        }
        if let Some(outside) = &said.outside {
            let text = outside.for_agent();
            let text =
                text.map_err(|error| End::NotAccepted(format!("ADE cannot send it: {error}")))?;
            blocks.push(json!({ "type": "text", "text": text }));
        }
        if let Some(told) = self.told.take() {
            let text = side::for_agent(&told);
            let text =
                text.map_err(|error| End::NotAccepted(format!("ADE cannot send it: {error}")))?;
            blocks.push(json!({ "type": "text", "text": text }));
        }
        Ok(blocks.into())
    }

    async fn save_now(&mut self) -> Result<(), String> {
        self.save_if(false).await
    }

    /// With `only_open`, nothing is saved in a session that the user has settled.
    async fn save_if(&mut self, only_open: bool) -> Result<(), String> {
        let mut work = self.transcript.take();
        work.only_open = only_open;
        work.queue = self.take_queue();
        work.tries = self.tries.take();
        if work.turn_starts {
            self.sends = self.agent.is_some();
            work.stage = self.sends.then_some(Stage::Sends);
        }
        (work.guard, work.item) = (self.guard.is_some(), self.guard.take().flatten());
        let saved = self
            .agents
            .store
            .save(&self.id, work)
            .map_err(|error| error.to_string())?;
        match saved.await {
            Ok(saved) => saved.map(drop),
            Err(_) => Err("the server is stopping".to_owned()),
        }
    }

    /// What is saved about this session.
    async fn live(&self) -> Option<store::LiveSession> {
        let num = self.agents.store.session_num(&self.id)?;
        let live = self
            .agents
            .store
            .read(move |conn| store::read_live(conn, num));
        live.await.ok().flatten()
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

    /// Runs one turn, whose message is already saved. An error means that the server stops.
    /// The first turn.
    async fn begin(&mut self, first: First) -> Result<(), End> {
        self.transcript = first.transcript;
        self.transcript.set_thinking(self.thinking.clone());
        self.room = first.room;
        let over = self.turn(&first.said, first.received).await;
        // It can end before there is an agent, such as in the commands for a new copy.
        self.room = None;
        over
    }

    async fn turn(&mut self, said: &Said, received: std::time::Instant) -> Result<(), End> {
        self.user_stops = false;
        self.hurried = false;
        self.hold = false;
        self.halted = false;
        self.hear_user(said).await;
        let mut end = match self.work(said, received).await {
            Ok(end) | Err(end) => end,
        };
        // When the computer shuts down, the agent can end just before this server.
        if matches!(end, End::Failed(_)) {
            let closing = self.agents.stop.cancelled();
            if tokio::time::timeout(AT_ONCE, closing).await.is_ok() {
                end = End::Closing;
            }
        }
        match end {
            // The next server goes on with it.
            End::Closing => {
                self.end_agent().await;
                while !self.unsaved.is_empty() {
                    let _ = self.saved().await;
                }
                return Err(end);
            }
            End::Stopped | End::Failed(_) => self.end_agent().await,
            End::Reason(_) | End::Refused(_) | End::NotAccepted(_) => {}
        }
        self.steering = None;
        if self.queue.on_its_way.take().is_some() {
            self.queue_changed = true;
        }
        if self.from_link.take().is_some() {
            // Nothing goes on when the task is over.
            self.end_agent().await;
        }
        let ended_well = match &end {
            End::Reason(reason) if reason == "end_turn" => true,
            // A stop has paused the queue already. What the user sent after it may go.
            End::Reason(reason) if reason == "cancelled" => self.user_stops,
            End::Stopped => self.user_stops,
            _ => false,
        };
        if !ended_well {
            self.pause();
            self.halted = true;
        }
        match &end {
            End::Refused(problem) if problem.code == acp::AUTH_REQUIRED => {
                self.note_last(How::SignedOut);
            }
            End::Reason(_) if !self.user_stops => self.note_last(How::Answered),
            _ => {}
        }
        self.finish(&end);
        Ok(())
    }

    fn note_last(&self, how: How) {
        self.agents.note_use(&self.agent_id(), how);
    }

    /// After the run of a schedule, a message of the user says that somebody is there.
    async fn hear_user(&self, said: &Said) {
        let session = self.agents.session(&self.id);
        let is_new = |run: &crate::model::OfSchedule| run.over && !run.heard;
        let run = session.and_then(|session| session.schedule);
        if said.from.is_some() || !run.as_ref().is_some_and(is_new) {
            return;
        }
        let work = Work {
            heard: true,
            ..Work::default()
        };
        if let Ok(saved) = self.agents.store.save(&self.id, work) {
            let _ = saved.await;
        }
    }

    /// The run of a schedule is over. Its agent ends first, so that it can't ask for more.
    async fn end_run(&mut self) -> Result<(), String> {
        self.end_agent().await;
        self.pause();
        self.cancel_requests();
        // Nobody is left who could get these answers.
        drop(self.transcript.cancel_asks());
        self.end_commands().await;
        self.pause();
        self.save_now().await
    }

    /// Closes the turn, with a notice if the user should know why it ended.
    fn finish(&mut self, end: &End) {
        let error = |text: &str| Some((Level::Error, text.to_owned(), None));
        let info = |text: &str| Some((Level::Info, text.to_owned(), None));
        let notice = match end {
            End::Closing => None,
            End::Stopped => info("Stopped"),
            End::Failed(text) => error(text),
            End::NotAccepted(text) => error(&format!("{text}. ADE did not send your message")),
            End::Refused(problem) if problem.code == acp::AUTH_REQUIRED => {
                let text = format!("{} is not signed in", self.agent_name());
                Some((Level::Error, text, Some(Action::SignIn)))
            }
            End::Refused(problem) if problem.code == acp::QUOTA_EXCEEDED => error(&format!(
                "{} reached a limit: {}",
                self.agent_name(),
                shown_error(&problem.message)
            )),
            End::Refused(problem) => error(&format!(
                "{} reported an error: {}",
                self.agent_name(),
                shown_error(&problem.message)
            )),
            End::Reason(reason) => match reason.as_str() {
                "end_turn" => None,
                // In the run of a schedule, this is no stop of the user.
                "cancelled" if !self.user_stops && self.is_alone() => {
                    error("The agent stopped by itself")
                }
                "cancelled" => info("Stopped"),
                "max_tokens" => info("The reply was cut off. Send \"continue\" to go on"),
                "max_turn_requests" => info("Step limit reached. Send \"continue\" to go on"),
                "refusal" => error("The agent refused"),
                other => info(&format!("The agent ended with: {}", shown_error(other))),
            },
        };
        // An agent can go on with it after its turn.
        if !matches!(end, End::Reason(reason) if reason == "end_turn") {
            self.transcript.stop_compacting();
        }
        let closed = self.transcript.finish(notice);
        if let End::Refused(problem) = end
            && problem.code == acp::QUOTA_EXCEEDED
        {
            self.transcript.reached(Reached {
                until: problem.resets_at(),
                waits: self.agents.rules.get().goes_on_after_limit,
                tries: None,
            });
        }
        // The agent can still wait for these. If it has ended, that is no problem any more.
        for closed in closed {
            let _ = self.close(&closed);
        }
        self.save();
    }

    async fn work(&mut self, said: &Said, received: std::time::Instant) -> Result<End, End> {
        self.wait_for_start().await?;
        self.check_folder()?;
        self.wait_for_files().await?;
        self.prepare().await?;
        self.hear_main().await?;
        // While the agent starts. It gets its message when this is done.
        let noted = self.note_files(said);
        let guarded = self.is_guarded();
        if guarded {
            self.transcript.guard();
            self.requests.forget_allowed();
            if self.agent.as_ref().is_some_and(|agent| !agent.guarded) {
                self.end_agent().await;
            }
        }
        if self.agent.is_none()
            && let Err(end) = self.connect().await
        {
            if self.agent.is_some() && matches!(end, End::Failed(_)) {
                self.note_last(How::Failed);
            }
            // It has no session, so it is of no use.
            self.end_agent().await;
            return Err(end);
        }
        // In this order, because a model can bring its own mode.
        self.set_options().await?;
        self.set_ask_mode().await?;
        if self.main.is_some() && !self.agent()?.asks {
            return Err(End::Failed(format!(
                "{} decides by itself when to ask, so ADE can't make sure that it only reads",
                self.agent_name()
            )));
        }

        let mut prompt = self.blocks(said).await?;
        if let (Some(text), Some(blocks)) = (&self.prepare, prompt.as_array_mut()) {
            blocks.push(json!({ "type": "text", "text": text }));
        }
        if let (Some(text), Some(blocks)) = (self.went_back().await?, prompt.as_array_mut()) {
            blocks.push(json!({ "type": "text", "text": text }));
        }
        if let Some(noted) = noted
            && let Ok(Some(noted)) = noted.await
        {
            self.queue_work(Work {
                noted: Some(noted),
                ..Work::default()
            });
        }
        self.point = None;
        let params = json!({ "sessionId": self.agent()?.session, "prompt": prompt });
        // First, so that no agent gets a message twice after a crash. An agent that ran already has
        // this from the commit of its message, because one more would take time.
        if !self.sends {
            self.note_stage(Stage::Sends);
            self.all_saved().await?;
        }
        let id = self.request("session/prompt", params)?;
        self.note_stage(Stage::Given);
        self.transcript.sent();
        let mut clock = Some(Clock {
            received,
            sent: std::time::Instant::now(),
        });
        let mut stop_by = None;
        if self.hurried && !self.agent()?.steers {
            self.user_stops = true;
            self.note_stage(Stage::Stopped);
            self.stop_turn()?;
            stop_by = Some(Instant::now() + STOP_TIME);
        }
        // The turn is over, but the agent still has to say whether it took a last message.
        let mut ended: Option<End> = None;
        loop {
            if self.steering.is_none()
                && let Some(end) = ended
            {
                return Ok(end);
            }
            if stop_by.is_none() && ended.is_none() {
                self.steer().await?;
            }
            match self.next(stop_by).await? {
                Next::Message(
                    Message::Response {
                        id: answered,
                        result,
                    },
                    _,
                ) if answered == id => {
                    ended = Some(match result {
                        Ok(result) => match read::<acp::Prompted>(&result) {
                            Ok(prompted) => {
                                self.worked = true;
                                // The agent forgets a message that it refused.
                                if prompted.stop_reason != "refusal" {
                                    self.has_heard();
                                }
                                if let Some(heard) = self.told_to.take()
                                    && prompted.stop_reason != "refusal"
                                {
                                    self.queue_work(Work {
                                        side_heard: Some(heard),
                                        ..Work::default()
                                    });
                                }
                                if let Some(usage) = prompted.usage {
                                    self.meter.turn(&usage);
                                }
                                End::Reason(prompted.stop_reason)
                            }
                            Err(_) => return Err(Broken::Unreadable.into()),
                        },
                        // An error can be how an agent reacts to being stopped.
                        Err(_) if self.user_stops => End::Reason("cancelled".to_owned()),
                        Err(problem) => End::Refused(problem),
                    });
                    stop_by = Some(Instant::now() + STOP_TIME);
                }
                Next::Message(
                    Message::Response {
                        id: answered,
                        result,
                    },
                    _,
                ) if self
                    .steering
                    .as_ref()
                    .is_some_and(|s| s.request == answered) =>
                {
                    self.steered(result);
                }
                // Nobody will answer it any more.
                Next::Message(Message::Permission { id, .. }, _) if stop_by.is_some() => {
                    self.answer(&id, &no_answer())?;
                }
                Next::Message(Message::Elicitation { id, .. }, _) if stop_by.is_some() => {
                    self.answer(&id, &no_reply())?;
                }
                Next::Message(message, bytes) => {
                    let arrived = std::time::Instant::now();
                    self.hold &= !matches!(message, Message::Update { .. });
                    self.follow(message, bytes).await?;
                    self.check_mode()?;
                    if self.transcript.has_open_text()
                        && let Some(clock) = clock.take()
                    {
                        self.report_time(&clock, arrived).await?;
                    }
                }
                Next::Command(Command::Stop) => {
                    self.pause();
                    self.cancel_requests();
                    self.user_stops = true;
                    self.note_stage(Stage::Stopped);
                    self.stop_turn()?;
                    stop_by.get_or_insert(Instant::now() + STOP_TIME);
                }
                Next::Command(Command::WaitingNow { id, reply }) => {
                    let is_outside = |m: &Queued| m.id == id && m.outside.is_some();
                    let waits = self.queue.messages.iter().any(is_outside);
                    let steers = self.agent()?.steers && stop_by.is_none() && !waits;
                    let result = self.hurry(&id, steers).await;
                    let stop = result.is_ok() && !steers;
                    let _ = reply.send(result);
                    if stop && stop_by.is_none() {
                        self.user_stops = true;
                        self.note_stage(Stage::Stopped);
                        self.stop_turn()?;
                        stop_by = Some(Instant::now() + STOP_TIME);
                    }
                }
                Next::Command(command) => self.obey(command).await?,
                // Nobody knows whether the agent took the last message, so the user decides.
                Next::TimeIsUp => {
                    if let Some(end) = ended {
                        self.pause();
                        return Ok(end);
                    }
                    return Err(End::Stopped);
                }
            }
        }
    }

    /// For a side chat: takes over what has changed in the other session since the last question.
    async fn hear_main(&mut self) -> Result<(), End> {
        let Some(main) = self.main.clone() else {
            return Ok(());
        };
        self.told_refused = false;
        let gone = || End::Failed("The other chat is gone".to_owned());
        let (num, heard) = {
            let sessions = self.agents.store.sessions();
            let sessions = sessions.borrow();
            let main = sessions.get(&main).ok_or_else(gone)?;
            let heard = sessions.get(&self.id).map_or(0, |own| own.side_heard);
            (main.num, heard)
        };
        let store = &self.agents.store;
        let read = store.read(move |conn| {
            let live = store::read_live(conn, num)?;
            Ok((live, side::told(conn, num, heard, None)?))
        });
        let (live, told) = read.await.map_err(|error| {
            log(format_args!("{}: cannot read {main}: {error:#}", self.id));
            End::Failed("ADE cannot read the other chat".to_owned())
        })?;
        if told.guarded && !self.is_guarded() {
            self.queue_work(Work {
                guard: true,
                ..Work::default()
            });
            self.all_saved().await?;
        }
        (self.told, self.told_to) = (Some(told.text), Some(told.last));
        // Once for each change, so that a choice that the agent refuses does not come back.
        let chosen = live.ok_or_else(gone)?.chosen;
        if chosen != self.main_chosen {
            self.main_chosen.clone_from(&chosen);
            self.chosen = chosen;
        }
        Ok(())
    }

    /// Notes what is in the files right before a message of the user.
    fn note_files(&self, said: &Said) -> Option<tokio::task::JoinHandle<Option<back::Noted>>> {
        let is_own = said.from.is_none() && said.outside.is_none();
        let session = self.agents.session(&self.id)?;
        let folder = session
            .folder
            .filter(|_| is_own && !session.side && session.link.is_none())?;
        let agents = Arc::clone(&self.agents);
        Some(tokio::spawn(back::note(agents, folder.into())))
    }

    /// What the agent has to hear after the user went back.
    async fn went_back(&mut self) -> Result<Option<String>, End> {
        let Some(back) = self.back.clone() else {
            return Ok(None);
        };
        let failed = || End::NotAccepted("ADE cannot read this chat".to_owned());
        let told = if back.point.is_some() {
            None
        } else {
            let (num, before) = {
                let sessions = self.agents.store.sessions();
                let sessions = sessions.borrow();
                let entry = sessions.get(&self.id).ok_or_else(failed)?;
                let turn = entry.turn.as_ref();
                (entry.num, turn.map(|last| last.turn.start))
            };
            let store = &self.agents.store;
            let told = store.read(move |conn| side::told(conn, num, 0, before));
            Some(told.await.map_err(|_| failed())?.text)
        };
        let text = back::for_agent(&back, told.as_deref());
        text.map(Some).map_err(|_| failed())
    }

    /// The user edits an earlier message: it leaves the chat, with all that came after it. An error
    /// is for the user to read, and then nothing has changed.
    async fn go_back(&mut self, seen: &back::Seen, now: Option<String>) -> Result<(), String> {
        if self.transcript.has_open_rows() || !self.queue.messages.is_empty() {
            return Err(BUSY.to_owned());
        }
        if self.has_commands() {
            let text = "Something that this session began still runs. Wait until it is done, or \
                        stop it";
            return Err(text.to_owned());
        }
        let target = back::find_seen(&self.agents, &self.id, seen).await?;
        // First, so that nothing of it writes into the files any more.
        self.end_agent().await;
        self.settle().await?;
        let mut said = None;
        if let Some(now) = &now {
            said = back::put_files(&self.agents, &self.id, &target, now).await?;
        }
        let (files, moved) = (now.is_some(), said.is_some());
        let mut transcript = Transcript::default();
        transcript.set_thinking(self.thinking.clone());
        if let Some(text) = said {
            transcript.notice(Level::Info, text);
        }
        let back = target.back(files);
        let mut work = transcript.take();
        work.back = Some(back.clone());
        work.returning = moved.then_some(None);
        work.bodies.insert(
            0,
            EventBody::Back {
                row_id: target.row_id,
                row: seen.row,
            },
        );
        let saved = self.agents.store.save_now(&self.id, work).await;
        saved.map_err(|problem| match now.filter(|_| moved) {
            Some(now) => format!(
                "The files went back, but the chat did not: {problem}. {}",
                back::until_now(&now)
            ),
            None => problem,
        })?;
        self.transcript = transcript;
        (self.back, self.remember, self.point) = (back, None, None);
        (self.worked, self.halted) = (false, false);
        Ok(())
    }

    /// Nobody can allow anything in a side chat, whatever it is.
    fn refuse_all(&mut self, id: &RawValue, ask: acp::Permission, bytes: usize) -> Result<(), End> {
        let mut options = ask.options.iter();
        let no = options.find(|option| option.kind == OptionKind::RejectOnce);
        let answer = no.map_or_else(
            no_answer,
            |no| json!({ "outcome": { "outcome": "selected", "optionId": no.option_id } }),
        );
        if Some(&ask.session) == self.agent.as_ref().map(|agent| &agent.session) {
            self.transcript.tool(ask.tool, false, bytes)?;
            if !std::mem::replace(&mut self.told_refused, true) {
                let text = "A side chat can only read, so ADE refused what the agent asked for";
                self.transcript.notice(Level::Info, text);
            }
        }
        self.answer(id, &answer)
    }

    /// Lets a message go before all others.
    async fn hurry(&mut self, id: &str, into_turn: bool) -> Result<(), String> {
        if self.is_steering(id) {
            return Ok(());
        }
        let when = if into_turn {
            When::NextStep
        } else {
            When::AfterTurn
        };
        self.put_first(id, when)?;
        self.save_now().await
    }

    /// Nothing may start in a copy that is being deleted.
    fn check_folder(&self) -> Result<(), End> {
        let session = self.agents.session(&self.id);
        let folder = session.and_then(|session| session.folder);
        if folder.is_some_and(|folder| self.agents.in_use.is_going(Path::new(&folder))) {
            let text = "ADE is deleting the folder of this session";
            return Err(End::Failed(text.to_owned()));
        }
        Ok(())
    }

    /// Writes down how long the first text took, split between ADE and the agent.
    async fn report_time(&mut self, clock: &Clock, arrived: std::time::Instant) -> Result<(), End> {
        self.all_saved().await?;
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
        self.connecting = true;
        let connected = self.make_session().await;
        self.connecting = false;
        connected
    }

    async fn make_session(&mut self) -> Result<(), End> {
        let failed = |text: &str| End::Failed(text.to_owned());
        let agents = Arc::clone(&self.agents);
        let agent_id = self.agent_id();
        let program = agents
            .program(&agent_id)
            .ok_or_else(|| failed("This server does not have this agent any more"))?;
        let live = self.live().await;
        let live = live.ok_or_else(|| failed("ADE cannot read this session"))?;
        if !Path::new(&live.folder).is_dir() {
            return Err(failed("The folder of this session does not exist any more"));
        }
        self.transcript.set_folder(live.folder.clone());

        let place = if let Some(room) = self.room.take() {
            Some(room)
        } else if std::mem::take(&mut self.after_sign_in) {
            agents.room_after_sign_in(&agent_id).await
        } else {
            agents.room().await
        };
        let place = place.ok_or_else(|| failed(FULL))?;
        let (project_key, tool_server) = self.place(&live.folder);
        let variables = agents
            .variables
            .usable(project_key.clone(), Environment::Development)
            .await
            .map_err(|error| {
                log(format_args!(
                    "{}: cannot read variables: {error:#}",
                    self.id
                ));
                failed("ADE cannot read the variables of this project")
            })?;
        let plain: Vec<_> = variables
            .iter()
            .filter(|(_, usable)| usable.kind == Kind::Plain && self.main.is_none())
            .filter_map(|(name, usable)| Some((name.as_str(), usable.value.as_ref()?.reveal())))
            .collect();
        let folder = Path::new(&live.folder);
        let process =
            Process::start(&program, folder, &plain, place, Errors::Log).map_err(|error| {
                agents.note_use(&agent_id, How::Failed);
                End::Failed(format!("{} cannot start: {error}", program.name))
            })?;
        // For the next server, if this one can't end it.
        self.queue_work(Work {
            process: processes::name_of(process.id()),
            ..Work::default()
        });
        self.agent = Some(Agent {
            _runs: agents.running.add(&self.id, process.id()),
            process,
            access: None,
            apps: Vec::new(),
            session: String::new(),
            last_id: 0,
            mode: None,
            mode_option: None,
            offers: Vec::new(),
            steers: false,
            sees_images: false,
            forks: false,
            guarded: self.is_guarded(),
            asks: false,
        });

        // Links are only for signing in, which has a process of its own. With `terminal_output`,
        // adapters say the exit code of a command. Without it, a check has no result. With `compaction`,
        // they say when they make the context smaller. With `cursors`, they name points to go back to.
        let params = acp::initialize(&json!({ "elicitation": { "form": {} },
            "session": { "tokenUsage": {}, "compaction": {}, "cursors": {} },
            "_meta": { "terminal_output": true },
        }));
        let started: acp::Initialized = self.call("initialize", params).await?;
        if started.protocol_version != 1 {
            return Err(failed("This agent speaks another version of the protocol"));
        }

        let abilities = Abilities {
            steers: started.steers(),
            sees_images: started.agent_capabilities.prompt_capabilities.image,
            continues: started.agent_capabilities.continue_with().is_some(),
        };
        let agent = self.agent()?;
        (agent.steers, agent.sees_images) = (abilities.steers, abilities.sees_images);
        agent.forks = started
            .agent_capabilities
            .session_capabilities
            .fork
            .is_some();
        self.queue_work(Work {
            abilities: Some(abilities),
            ..Work::default()
        });

        let can = started.agent_capabilities;
        let mut servers = Vec::new();
        // Otherwise a link could lead on to what it does not allow. And a side chat only reads.
        if can.mcp_capabilities.http && !self.is_linked() && self.main.is_none() {
            let apps = &agents.connected;
            let session = agents.session(&self.id);
            let who = Who {
                project: project_key.as_deref(),
                // The id of no agent, should the session be gone.
                agent: Some(session.as_ref().map_or("", |one| one.agent.as_str())),
            };
            let only = session.as_ref().and_then(|one| one.begun.apps.clone());
            let apps = apps.for_project(who, &tool_server, only.as_deref()).await;
            let opened = agents.tools.open(&self.id, &tool_server, apps.clone());
            let (access, entries) = opened.map_err(|error| End::Failed(error.to_string()))?;
            let agent = self.agent()?;
            agent.access = Some(access);
            agent.apps.clone_from(&apps);
            self.transcript.set_tool_server(tool_server);
            self.transcript.set_apps(apps);
            servers = entries;
        }
        let mut params = json!({ "cwd": live.folder, "mcpServers": servers });
        let is_new = live.agent_session.is_none();
        if is_new && let Some(settings) = self.fork(&params).await? {
            return self.begin_with(&settings, false);
        }
        let settings: Settings = match live.agent_session {
            None => {
                let mut settings: Settings = self.call("session/new", params).await?;
                let session = settings.session_id.take();
                let session = session.ok_or(End::from(Broken::Unreadable))?;
                self.remember = Some(session.clone());
                self.worked = false;
                self.agent()?.session = session;
                if program.ask_mode.is_none() && self.back.is_none() {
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
                let method = can.continue_with().ok_or_else(|| {
                    failed("This agent cannot continue an earlier session. Start a new session")
                })?;
                self.call(method, params).await?
            }
        };
        self.begin_with(&settings, is_new)
    }

    /// After the user went back: makes a new session that knows what the earlier one knew at that
    /// point. Nothing when the agent can't, and then it gets the text of the chat.
    async fn fork(&mut self, params: &Value) -> Result<Option<Settings>, End> {
        let point = self.back.as_ref().and_then(|back| back.point.clone());
        let Some(Point { session, cursor }) = point else {
            return Ok(None);
        };
        let mut params = params.clone();
        (params["sessionId"], params["cursorId"]) = (session.into(), cursor.into());
        let made = match self.agent()?.forks {
            true => self.call::<Settings>("session/fork", params).await,
            false => Err(End::Refused(acp::RpcError::default())),
        };
        let problem = match made {
            Ok(mut settings) => {
                let session = settings.session_id.take();
                let session = session.ok_or(End::from(Broken::Unreadable))?;
                self.remember = Some(session.clone());
                self.worked = false;
                self.agent()?.session = session;
                return Ok(Some(settings));
            }
            Err(End::Refused(problem)) if problem.code != acp::AUTH_REQUIRED => problem,
            Err(end) => return Err(end),
        };
        log(format_args!(
            "{}: the agent cannot go back: {}",
            self.id,
            shown_error(&problem.message)
        ));
        if let Some(back) = &mut self.back {
            back.point = None;
        }
        self.queue_work(Work {
            back: Some(self.back.clone()),
            ..Work::default()
        });
        let text = format!(
            "{} could not go back to this point, so it gets the text of the chat",
            self.agent_name()
        );
        self.transcript.notice(Level::Info, text);
        self.save();
        Ok(None)
    }

    fn begin_with(&mut self, settings: &Settings, is_new: bool) -> Result<(), End> {
        let agent = self.agent()?;
        agent.mode_option = settings.mode_option().map(|option| option.id);
        agent.mode = settings.modes.as_ref().map(|m| m.current_mode_id.clone());
        self.take_settings(settings, is_new)
    }

    /// The project of this session, and the name of ADE's tools. An older session gets them now.
    fn place(&mut self, folder: &str) -> (Option<String>, String) {
        let known = {
            let sessions = self.agents.store.sessions();
            let sessions = sessions.borrow();
            sessions.get(&self.id).and_then(|entry| {
                let server = entry.tool_server.clone()?;
                Some((entry.project_key.clone(), server))
            })
        };
        known.unwrap_or_else(|| {
            let place = (project::key(Path::new(folder)), mcp::new_server_name());
            self.queue_work(Work {
                place: Some(place.clone()),
                ..Work::default()
            });
            place
        })
    }

    /// Takes over the complete options of the session, as the agent reports them.
    fn take_settings(&mut self, settings: &Settings, is_new: bool) -> Result<(), End> {
        let agent = self.agent()?;
        if let Some(option) = settings.mode_option() {
            agent.mode = Some(option.current);
        }
        if let Some(offers) = options::read(settings)
            && (is_new || offers != agent.offers)
        {
            agent.offers.clone_from(&offers);
            self.save_options(offers, is_new);
        }
        Ok(())
    }

    /// Takes over the commands of the agent. They are complete each time.
    fn take_commands(&mut self, commands: Vec<AgentCommand>) {
        if self.announced.as_ref() != Some(&commands) {
            self.announced = Some(commands.clone());
            self.queue_work(Work {
                commands: Some(commands),
                ..Work::default()
            });
        }
    }

    fn take_title(&mut self, title: &str) {
        let words: Vec<_> = title.split_whitespace().collect();
        let title = short_title(&visible_line(&words.join(" ")));
        if !title.is_empty() && self.named.as_ref() != Some(&title) {
            self.named = Some(title.clone());
            self.queue_work(Work {
                title: Some(title),
                ..Work::default()
            });
        }
    }

    fn save_options(&mut self, offers: Vec<Offer>, for_new_sessions: bool) {
        self.queue_work(Work {
            options: Some(Options {
                offers,
                chosen: self.chosen.clone(),
                for_new_sessions,
            }),
            ..Work::default()
        });
    }

    /// Saves a choice of the user. An error is for the user to read.
    async fn choose(&mut self, option: String, value: String) -> Result<(), String> {
        let offers = match &self.agent {
            Some(agent) if !agent.offers.is_empty() => agent.offers.clone(),
            _ => {
                let live = self.live().await.ok_or("ADE cannot read this session")?;
                match live.offers {
                    Some(offers) => offers,
                    None => self
                        .agents
                        .offers(&self.agent_id())
                        .await
                        .map_err(|_| "ADE cannot read what this agent offers")?,
                }
            }
        };
        let choice = Chosen::from([(option.clone(), value)]);
        options::check(&offers, &choice)?;
        let is_model = |id: &str| {
            let offer = offers.iter().find(|offer| offer.id == id);
            offer.is_some_and(|offer| offer.category == Category::Model)
        };
        if is_model(&option) {
            // The other choices were made for the model before.
            self.chosen.retain(|id, _| is_model(id));
        }
        self.chosen.extend(choice);
        self.save_options(offers, false);
        Ok(())
    }

    /// Passes a new choice to an agent that rests.
    async fn apply_now(&mut self) -> Result<(), End> {
        if let Err(end) = self.set_options().await {
            let End::NotAccepted(text) = end else {
                return Err(end);
            };
            self.transcript.notice(Level::Error, text);
            self.save();
        }
        self.set_ask_mode().await
    }

    /// Makes sure that the agent works with what the user chose. Work never goes on with another
    /// model in silence: a choice that the agent does not accept is given up with a notice.
    async fn set_options(&mut self) -> Result<(), End> {
        // A model can bring its own mode.
        self.agent()?.asks = false;
        let mut wanted: Vec<_> = self.chosen.clone().into_iter().collect();
        let offers = &self.agent()?.offers;
        let category = |id: &str| Some(offers.iter().find(|offer| offer.id == id)?.category);
        // The model decides about the others.
        wanted.sort_by_key(|(id, _)| category(id));
        for (id, value) in wanted {
            let Some(offer) = self.offer(&id)? else {
                return Err(self.give_up(&id, &id, &value)?);
            };
            if offer.value == value {
                continue;
            }
            if offer.choice(&value).is_some() {
                let session = self.agent()?.session.clone();
                let params = json!({ "sessionId": session, "configId": id, "value": value });
                match self.call("session/set_config_option", params).await {
                    Ok(settings) => self.take_settings(&settings, false)?,
                    Err(End::Refused(problem)) if problem.code != acp::AUTH_REQUIRED => {}
                    Err(end) => return Err(end),
                }
                let agent = self.agent()?;
                // Nothing said which mode it has now, so it must be set again.
                if agent.mode_option.is_none() && agent.mode.is_some() {
                    agent.mode = Some(String::new());
                }
            }
            if self.offer(&id)?.is_none_or(|offer| offer.value != value) {
                return Err(self.give_up(&id, &offer.name, &offer.name_of(&value))?);
            }
        }
        Ok(())
    }

    fn offer(&mut self, id: &str) -> Result<Option<Offer>, End> {
        let offers = &self.agent()?.offers;
        Ok(offers.iter().find(|offer| offer.id == id).cloned())
    }

    /// Forgets a choice, so that the app shows again what the agent really uses.
    fn give_up(&mut self, id: &str, option: &str, value: &str) -> Result<End, End> {
        self.chosen.remove(id);
        let offers = self.agent()?.offers.clone();
        let mut text = format!("{} did not accept \"{value}\"", self.agent_name());
        match offers.iter().find(|offer| offer.id == id) {
            Some(offer) if !offer.value.is_empty() => {
                let current = offer.name_of(&offer.value);
                text.push_str(&format!(" for {option}, and stays with \"{current}\""));
            }
            _ => text.push_str(&format!(" for {option}")),
        }
        self.save_options(offers, false);
        Ok(End::NotAccepted(text))
    }

    /// Makes sure that the agent is in the mode that asks for approval, before every turn. An
    /// earlier answer, or the agent itself, can have changed it.
    async fn set_ask_mode(&mut self) -> Result<(), End> {
        let agent_id = self.agent_id();
        let agents = Arc::clone(&self.agents);
        let Some(wanted) = agents
            .program(&agent_id)
            .and_then(|program| program.ask_mode.clone())
        else {
            return Ok(());
        };
        let agent = self.agent()?;
        if agent.mode.as_ref() == Some(&wanted) {
            agent.asks = true;
            return Ok(());
        }
        let session = agent.session.clone();
        if let Some(option) = agent.mode_option.clone() {
            let params = json!({ "sessionId": session, "configId": option, "value": wanted });
            agent.mode = None;
            let settings: Settings = self.call("session/set_config_option", params).await?;
            // Only the answer counts.
            self.agent()?.mode = None;
            self.take_settings(&settings, false)?;
        } else if agent.mode.is_some() {
            let params = json!({ "sessionId": session, "modeId": wanted });
            // The answer says nothing about the mode. An agent that chose another one reports it
            // before the answer.
            agent.mode = None;
            self.call::<Value>("session/set_mode", params).await?;
            self.agent()?.mode.get_or_insert_with(|| wanted.clone());
        }
        let agent = self.agent()?;
        if agent.mode.as_ref() == Some(&wanted) {
            agent.asks = true;
            return Ok(());
        }
        Err(End::Failed(format!(
            "{} did not switch to the mode that asks for approval (\"{wanted}\"), so ADE did not \
             send your message",
            self.agent_name()
        )))
    }

    /// A schedule started it, and nobody is there.
    fn is_alone(&self) -> bool {
        let session = self.agents.session(&self.id);
        session.is_some_and(|session| session.alone().is_some())
    }

    /// It got a no already. In the run of a schedule, it ends like every other question.
    fn nobody_can_see(&self, what: &'static str) {
        if self.is_alone() {
            self.agents.alone.asks(&self.id, what);
            let _ = self.agents.send(&self.id, Command::Stop);
        }
    }

    /// With text that other people wrote, and in the run of a schedule, an agent may not leave the
    /// mode that asks.
    fn check_mode(&mut self) -> Result<(), End> {
        let wanted = self.agents.program(&self.agent_id());
        let wanted = wanted.and_then(|program| program.ask_mode.clone());
        let agent = self.agent()?;
        if !agent.asks || agent.mode == wanted {
            return Ok(());
        }
        if self.is_alone() {
            return Err(End::Failed(format!(
                "{} left the mode that asks before it does something. Nobody is there to see that, \
                 so ADE ended it",
                self.agent_name()
            )));
        }
        if self.main.is_some() {
            return Err(End::Failed(format!(
                "{} left the mode that asks before it does something. A side chat can only read, so \
                 ADE ended it",
                self.agent_name()
            )));
        }
        if !self.is_guarded() {
            return Ok(());
        }
        Err(End::Failed(format!(
            "{} left the mode that asks before it does something. This session has text that other \
             people wrote, so ADE ended it. Send a message to start it again",
            self.agent_name()
        )))
    }

    /// Sends a request and waits for its answer. While it makes its session, the agent has no
    /// work, so its updates are not shown.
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
                Next::Message(Message::Permission { id, .. }, _) if self.connecting => {
                    self.answer(&id, &no_answer())?;
                }
                Next::Message(Message::Elicitation { id, .. }, _) if self.connecting => {
                    self.answer(&id, &no_reply())?;
                }
                Next::Message(Message::Update { update, .. }, _) if self.connecting => match update
                {
                    Update::Mode(mode) => self.agent()?.mode = Some(mode),
                    Update::Commands(commands) => self.take_commands(commands),
                    Update::Title(title) => self.take_title(&title),
                    update @ (Update::Tokens { .. } | Update::State { .. }) => {
                        self.measure(&update)
                    }
                    _ => {}
                },
                Next::Message(message, bytes) => self.follow(message, bytes).await?,
                Next::Command(
                    command @ (Command::Retry { .. }
                    | Command::SetOption { .. }
                    | Command::End { .. }),
                ) if self.applying => self.later.push_back(command),
                Next::Command(Command::Stop) => {
                    self.stop_early();
                    // It was sent before the stop.
                    for command in std::mem::take(&mut self.later) {
                        match command {
                            Command::Retry { reply, .. } => {
                                let _ = reply.send(Err("Stopped".to_owned()));
                            }
                            command => self.later.push_back(command),
                        }
                    }
                    return Err(End::Stopped);
                }
                Next::Command(command) => self.obey(command).await?,
                Next::TimeIsUp => {
                    let text = format!("{} did not answer in time", self.agent_name());
                    return Err(End::Failed(text));
                }
            }
        }
    }

    /// The user stops a turn whose agent has no work yet.
    fn stop_early(&mut self) {
        self.pause();
        self.cancel_requests();
        self.user_stops = true;
        self.note_stage(Stage::Stopped);
    }

    fn note_stage(&mut self, stage: Stage) {
        self.queue_work(Work {
            stage: Some(stage),
            ..Work::default()
        });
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
            () = self.agents.stop.cancelled() => {
                // A stop that came just before counts.
                while let Ok(command) = self.commands.try_recv() {
                    if matches!(command, Command::Stop) && self.transcript.works() {
                        self.note_stage(Stage::Stopped);
                    }
                }
                Err(End::Closing)
            }
            command = self.commands.recv() => {
                command.map(Next::Command).ok_or(End::Closing)
            }
            Some(news) = self.requests.news.recv() => Ok(Next::Command(Command::News(news))),
            Some(call) = self.calls.recv() => Ok(Next::Command(call)),
            line = line => {
                let mut line = line?;
                Ok(Next::Message(acp::read(&mut line)?, line.len()))
            }
            () = tokio::time::sleep_until(until.unwrap_or_else(Instant::now)),
                if until.is_some() => Ok(Next::TimeIsUp),
        }
    }

    /// Handles a message that is not the answer to a waiting request.
    /// Counts what the agent says about its use. It can come after the turn, too.
    fn measure(&mut self, update: &Update) {
        match update {
            Update::Tokens { model, usage } => self.meter.calls(model.as_deref(), usage),
            Update::State { cost, used } => {
                if let Some(cost) = cost {
                    self.meter.cost(cost.amount, &cost.currency);
                }
                if let Some(used) = used {
                    self.transcript.context(*used);
                }
            }
            _ => {}
        }
        if !self.transcript.works()
            && let Some(used) = self.meter.take(None)
        {
            self.queue_work(Work {
                used: Some(used),
                ..Work::default()
            });
        }
    }

    async fn follow(&mut self, message: Message, bytes: usize) -> Result<(), End> {
        // Who asks for something is at work.
        self.worked |= matches!(
            message,
            Message::Permission { .. } | Message::Elicitation { .. }
        );
        match message {
            Message::Update { session, update } if session == self.agent()?.session => {
                self.worked |= matches!(
                    update,
                    Update::Text { .. }
                        | Update::Thought(_)
                        | Update::Picture { .. }
                        | Update::Tool { .. }
                );
                // What comes now is not before the last point.
                if !matches!(
                    update,
                    Update::Tokens { .. } | Update::State { .. } | Update::Title(_) | Update::Other
                ) {
                    self.point = None;
                }
                match update {
                    Update::Text { text, message_id } => self.transcript.text(&text, message_id),
                    Update::Thought(text) => self.transcript.thought(&text),
                    Update::Picture {
                        picture,
                        message_id,
                    } => match self.take_picture(picture).await {
                        Some(ToolContent::Image(image)) => self.transcript.image(image),
                        Some(ToolContent::Text(text)) => self.transcript.text(&text, message_id),
                        _ => {}
                    },
                    Update::Plan(entries) => self.transcript.plan(entries),
                    Update::Tool { mut patch, new } => {
                        for content in patch.content.iter_mut().flatten() {
                            if let ToolContent::Picture(picture) = content {
                                let taken = self.take_picture(picture.clone()).await;
                                *content = taken.unwrap_or(ToolContent::Text(String::new()));
                            }
                        }
                        self.transcript.tool(patch, new, bytes)?;
                    }
                    Update::Mode(mode) => self.agent()?.mode = Some(mode),
                    Update::Settings(settings) => self.take_settings(&settings, false)?,
                    Update::Commands(commands) => self.take_commands(commands),
                    Update::Title(title) => self.take_title(&title),
                    update @ (Update::Tokens { .. } | Update::State { .. }) => {
                        self.measure(&update)
                    }
                    Update::Compaction(patch) => self.transcript.compact(patch),
                    Update::CompactionText { id, text } => self.transcript.compact_text(&id, &text),
                    Update::Point(point) => self.point = Some(point),
                    Update::Other => {}
                }
            }
            Message::Permission { id, ask } if self.main.is_some() => {
                self.refuse_all(&id, ask, bytes)?;
            }
            Message::Permission { id, ask } => {
                if ask.session != self.agent()?.session {
                    self.answer(&id, &no_answer())?;
                } else if let Some(option) = self.own_permission(&ask).await {
                    // The user answers ADE's own question, and not this one too.
                    let outcome = json!({ "outcome": "selected", "optionId": option });
                    self.transcript.tool(ask.tool, false, bytes)?;
                    self.answer(&id, &json!({ "outcome": outcome }))?;
                } else if let Some(option) = self
                    .allowed_by_link(&ask)
                    .or_else(|| self.allowed_edit(&ask))
                    .or_else(|| self.allowed_command(&ask))
                {
                    let outcome = json!({ "outcome": "selected", "optionId": option });
                    self.transcript.tool(ask.tool, false, bytes)?;
                    self.answer(&id, &json!({ "outcome": outcome }))?;
                } else if let Some(id) = self.transcript.ask(id, ask, bytes)? {
                    self.answer(&id, &no_answer())?;
                    self.nobody_can_see("It asked for an approval that ADE cannot show");
                }
            }
            Message::Withdrawn { id } => {
                if let Some(closed) = self.transcript.withdraw(&id) {
                    self.close(&closed)?;
                }
            }
            Message::Refused { id, code } => {
                self.agent()?.process.send(&acp::refusal(&id, code))?;
            }
            Message::Elicitation { id, .. } if self.main.is_some() => {
                self.answer(&id, &json!({ "action": "decline" }))?;
            }
            Message::Elicitation { id, ask } => {
                let ours = ask.session_id.as_ref() == Some(&self.agent()?.session);
                match questions::read(&ask).filter(|_| ours) {
                    Some(question) => self.transcript.question(id, question)?,
                    None => {
                        let message = acp::refusal(&id, acp::INVALID_PARAMS);
                        self.agent()?.process.send(&message)?;
                        self.transcript.notice(
                            Level::Error,
                            "The agent asked a question that ADE cannot show, so it got no answer",
                        );
                        self.nobody_can_see("It asked a question that ADE cannot show");
                    }
                }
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

    /// The yes of the user to all edits in the copy. Once for each, so that asking again counts at
    /// once.
    fn allowed_edit(&self, ask: &acp::Permission) -> Option<String> {
        let session = self.agents.session(&self.id)?;
        let may = session.begun.permission == Permission::Edits
            && session.worktree
            && !session.guarded
            && session.link.is_none()
            && !self.agents.rules.get().always_ask;
        if self.is_of_app(ask) {
            return None;
        }
        let paths = may.then(|| self.transcript.edits(&ask.tool)).flatten()?;
        let folder = session.folder?;
        let paths: Vec<_> = paths.iter().map(String::as_str).collect();
        if !setups::may_edit(Path::new(&folder), &paths) {
            return None;
        }
        let mut options = ask.options.iter();
        let once = options.find(|option| option.kind == OptionKind::AllowOnce)?;
        Some(once.option_id.clone())
    }

    /// The yes of the user to this command in a schedule. Without one, the schedule hears what it
    /// was, because the run ends here.
    fn allowed_command(&self, ask: &acp::Permission) -> Option<String> {
        let session = self.agents.session(&self.id)?;
        let run = session.alone()?;
        let folder = session.folder.as_deref()?;
        let command = self.transcript.command(&ask.tool, folder)?;
        if self.is_of_app(ask) {
            return None;
        }
        let wanted = Allowed {
            command,
            names: Vec::new(),
        };
        let may = session.worktree && !session.guarded && session.link.is_none();
        if !may || !run.commands.contains(&wanted) {
            self.agents.alone.wants(&self.id, wanted);
            return None;
        }
        let mut options = ask.options.iter();
        let once = options.find(|option| option.kind == OptionKind::AllowOnce)?;
        Some(once.option_id.clone())
    }

    /// Whether this is a tool of an app, which works in another place, whatever it says.
    fn is_of_app(&self, ask: &acp::Permission) -> bool {
        let apps = self.agent.as_ref().map_or(&[][..], |agent| &agent.apps);
        let of_app = |name: &str| apps.iter().any(|app| name.starts_with(&app.name));
        let known = self.transcript.open_call(&ask.tool.id);
        let mut calls = known.into_iter().chain([ask.tool.call()]);
        calls.any(|call| call.names.into_iter().flatten().any(of_app))
    }

    /// The yes of a link that allows everything, for as long as it does. It is none for edits when the
    /// rule says that they always ask.
    fn allowed_by_link(&self, ask: &acp::Permission) -> Option<String> {
        if !self.may_work_for_link() || !self.from_link.as_ref()?.full {
            return None;
        }
        if self.agents.rules.get().always_ask && self.transcript.may_edit(&ask.tool) {
            return None;
        }
        let mut options = ask.options.iter();
        let once = options.find(|option| option.kind == OptionKind::AllowOnce)?;
        Some(once.option_id.clone())
    }

    /// The answer to a question about a tool of ADE itself, or about one of an app: yes, because
    /// ADE looks at the call when it comes. Nothing when this can be anything else.
    async fn own_permission(&self, ask: &acp::Permission) -> Option<String> {
        let agent = self.agent.as_ref()?;
        agent.access.as_ref()?;
        let server = {
            let sessions = self.agents.store.sessions();
            let sessions = sessions.borrow();
            sessions.get(&self.id)?.tool_server.clone()?
        };
        let known = self.transcript.open_call(&ask.tool.id);
        let calls: Vec<_> = known.into_iter().chain([ask.tool.call()]).collect();
        let mut answer = OptionKind::AllowOnce;
        if let Some((app, tool)) = mcp::app_tool(&agent.apps, &calls) {
            match self.agents.connected.takes(app, &tool).await {
                Some(takes) => {
                    let takes: Vec<_> = takes.iter().map(String::as_str).collect();
                    if !mcp::may_call_app(&app.name, &tool, &takes, &calls) {
                        return None;
                    }
                }
                // The user has disconnected it, so there is nothing to ask.
                None => answer = OptionKind::RejectOnce,
            }
        } else if !mcp::may_call(&server, &calls) {
            return None;
        }
        let mut options = ask.options.iter();
        let once = options.find(|option| option.kind == answer)?;
        Some(once.option_id.clone())
    }

    /// Keeps an image of the agent. What ADE cannot show becomes a line with its name.
    async fn take_picture(&mut self, picture: acp::Picture) -> Option<ToolContent> {
        if self.transcript.leaves_images_out() {
            return None;
        }
        let folder = self.agents.session(&self.id)?.folder?;
        match self.agents.images.take(picture, &folder).await {
            Ok(image) => self
                .transcript
                .take_image(&image)
                .then_some(ToolContent::Image(image)),
            Err(name) => Some(ToolContent::Text(format!("[image: {name}]"))),
        }
    }

    /// Handles a command that does not start or stop a turn.
    async fn obey(&mut self, command: Command) -> Result<(), End> {
        match command {
            command @ Command::Begin(_) => self.later.push_back(command),
            Command::Prompt {
                said, when, reply, ..
            } => {
                let _ = reply.send(self.wait(said, when).await);
            }
            Command::FromOutside { reply, .. } => {
                let _ = reply.send(Err(news::LATER.to_owned()));
            }
            Command::Retry { reply, .. }
            | Command::End { reply }
            | Command::GoOn { reply, .. }
            | Command::AfterLimit { reply, .. }
            | Command::Settle { reply }
            | Command::GoBack { reply, .. }
            | Command::EndRun { reply }
            | Command::Guard { reply } => {
                let _ = reply.send(Err(BUSY.to_owned()));
            }
            Command::Tool { call, reply } => self.tool_call(call, reply).await?,
            Command::App { asked, reply } => self.app_call(asked, reply),
            Command::Secret {
                row_id,
                answer,
                reply,
            } => {
                let _ = reply.send(self.answer_secret(&row_id, answer).await);
            }
            Command::Approve {
                row_id,
                answer,
                reply,
            } => {
                let _ = reply.send(self.answer_command(&row_id, answer).await);
            }
            Command::Propose {
                row_id,
                state,
                url,
                reply,
            } => {
                let _ = reply.send(self.answer_proposal(&row_id, state, url));
            }
            Command::News(news) => self.hear(news),
            Command::WaitingRemove { id, reply } => {
                let result = if self.is_steering(&id) {
                    Err("The agent is already getting this message".to_owned())
                } else if self.take_out(&id).is_none() {
                    Err(NOT_WAITING.to_owned())
                } else {
                    self.save_now().await
                };
                let _ = reply.send(result);
            }
            // The agent gets ready, so there is nothing to stop yet.
            Command::WaitingNow { id, reply } => {
                let result = self.hurry(&id, true).await;
                self.hurried |= result.is_ok();
                let _ = reply.send(result);
            }
            Command::WaitingResume { reply } => {
                self.resume();
                let _ = reply.send(self.save_now().await);
            }
            Command::Answer {
                row_id,
                option_id,
                reply,
            } if self.requests.is_app_call(&row_id) => {
                let answered = self.answer_app_call(&row_id, &option_id);
                let _ = reply.send(answered.map_err(str::to_owned));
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
            Command::Reply {
                row_id,
                content,
                reply,
            } => match self.transcript.reply(&row_id, content) {
                Ok(closed) => {
                    let sent = self.close(&closed);
                    self.save();
                    let _ = reply.send(Ok(()));
                    sent?;
                }
                Err(problem) => {
                    let _ = reply.send(Err(problem));
                }
            },
            // The agent works, and must not get another mode now. So this waits for the next
            // message.
            Command::SetOption {
                option_id,
                value,
                reply,
            } => {
                let _ = reply.send(self.choose(option_id, value).await);
            }
            // Between turns, there can still be an approval for work in the background, and
            // everything that the agent asked ADE for.
            Command::Stop => {
                self.pause();
                self.cancel_requests();
                // Work in the background must not ask for more.
                self.user_stops = true;
                if self.transcript.has_open_rows() {
                    self.stop_turn()?;
                }
                self.transcript.stop_compacting();
                self.transcript.end_wait();
                self.save();
            }
            // After a new message, it is not over any more.
            Command::Release | Command::CleanUp => {}
        }
        Ok(())
    }

    /// Asks the agent to stop, and answers everything that it still waits for.
    fn stop_turn(&mut self) -> Result<(), End> {
        let params = json!({ "sessionId": self.agent()?.session });
        let cancel = json!({ "jsonrpc": "2.0", "method": "session/cancel", "params": params });
        self.agent()?.process.send(&cancel)?;
        for closed in self.transcript.cancel_asks() {
            self.close(&closed)?;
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

    /// Sends the result of an approval or question that is over.
    fn close(&mut self, closed: &Closed) -> Result<(), End> {
        self.answer(&closed.request, &closed.result)
    }

    async fn end_agent(&mut self) {
        if let Some(Agent {
            process, access, ..
        }) = self.agent.take()
        {
            // First, so that what it does at its end cannot ask for anything.
            drop(access);
            process.end().await;
        }
        if self.transcript.is_compacting() {
            self.transcript.stop_compacting();
            self.save();
        }
    }

    /// Queues what the transcript has collected.
    fn save(&mut self) {
        let mut work: Work = self.transcript.take();
        work.queue = self.take_queue();
        if work.bodies.is_empty() && work.queue.is_none() && work.waits_for_limit.is_none() {
            return;
        }
        if work.turn_ends {
            let ms = self.transcript.busy().as_millis();
            work.used = self.meter.take(Some(i64::try_from(ms).unwrap_or(i64::MAX)));
            work.after = self.end_point();
        }
        if self.worked {
            work.agent_session = self.remember.take();
        }
        self.queue_work(work);
        if self.transcript.take_look() {
            self.look.notify_one();
        }
    }

    /// Where the memory of the agent is now, when it can go back to that.
    fn end_point(&mut self) -> Option<Point> {
        let cursor = self.point.take()?;
        let agent = self.agent.as_ref().filter(|agent| agent.forks)?;
        Some(Point {
            session: agent.session.clone(),
            cursor,
        })
    }

    /// The messages that wait, if they are not on disk like this.
    fn take_queue(&mut self) -> Option<Arc<Queue>> {
        std::mem::take(&mut self.queue_changed).then(|| Arc::new(self.queue.clone()))
    }

    fn queue_work(&mut self, work: Work) {
        let bytes = work.size();
        match self.agents.store.save(&self.id, work) {
            Ok(saved) => self.unsaved.push_back((bytes, saved)),
            Err(error) => log(format_args!("{}: {error:#}", self.id)),
        }
    }

    /// Waits until the oldest queued work is on disk.
    async fn all_saved(&mut self) -> Result<(), End> {
        while !self.unsaved.is_empty() {
            self.saved().await?;
        }
        Ok(())
    }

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

fn read<T: DeserializeOwned>(result: &RawValue) -> serde_json::Result<T> {
    serde_json::from_str(result.get())
}

/// The agent's own words, for a notice.
fn shown_error(text: &str) -> String {
    visible_line(text).chars().take(MAX_ERROR).collect()
}
