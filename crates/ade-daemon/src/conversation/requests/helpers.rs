//! Work that the agent hands to another agent, and work that came from another server.
//! `docs/helpers.md` is the contract.

use std::path::PathBuf;

use super::{
    COMMAND, Conversation, News, OpenCommand, Task, has_ended, is_news, now, shown_id, wrong,
};
use crate::describe::{shorten, visible_line};
use crate::exposed::{check_command, check_for_link};
use crate::helpers::{self, MAX_AT_ONCE, MAX_DEEP, short};
use crate::links::LinkedCall;
use crate::links::away::{self, AgentThere};
use crate::log;
use crate::mcp::{Answer, HelperCall, Told};
use crate::model::{
    Author, CommandState, Environment, EventBody, Helper, OnServer, Place, Queued, RowBody,
    SentCode, Session, Stage, Waiting, When,
};
use crate::options::Chosen;
use crate::run::Done;
use crate::store::read_body;
use crate::transcript::row_id;

/// Of a task, in characters. The user can read it before it starts on another server.
const MAX_TASK: usize = 10_000;
const MAX_TITLE: usize = 80;

/// What makes a task for a helper another one, next to its words.
#[derive(Clone, PartialEq)]
pub(super) struct Handed {
    title: String,
    agent: String,
    model: Option<String>,
    /// The session of a helper that goes on.
    again: Option<String>,
}

/// A task of another server that this session works on.
pub(in crate::conversation) struct FromLink {
    /// The link was taken back, or that agent was stopped.
    pub end: tokio_util::sync::CancellationToken,
    /// The rule needs no yes for anything.
    pub full: bool,
}

/// What the agent hears when nobody waits for the end.
pub(super) fn ended(row_id: &str, helper: &Helper) -> String {
    format!(
        "The helper \"{}\" has ended. Call command_result with the id {}.",
        helper.title,
        shown_id(row_id)
    )
}

/// What the agent reads about a task that is over.
pub(super) fn told(
    place: &Place,
    state: CommandState,
    problem: Option<&str>,
    answer: &str,
) -> Answer {
    let Some(helper) = &place.helper else {
        return Answer::ok(answer);
    };
    let whose = match &place.server {
        Some(server) => format!("{} on {}", helper.name, visible_line(&server.name)),
        None => helper.name.clone(),
    };
    let mut text = format!("The helper \"{}\" ({whose}) ", helper.title);
    text.push_str(match state {
        CommandState::Refused => {
            return Answer::ok(format!("{text}did not start: the user there said no"));
        }
        CommandState::Done => "has ended. ",
        _ if problem.is_some() => "could not go on. ",
        _ => "was stopped. ",
    });
    // The problem can have such a text in it, too.
    if helper.withheld {
        text.push_str(
            "It has text that other people wrote, so ADE does not give you its answer or its \
             work. The user can read both, and can bring the work in. Go on without them",
        );
        return Answer::ok(text);
    }
    if let Some(problem) = problem {
        text.push_str(&format!("{}. ", problem.trim_end_matches('.')));
    }
    if let Some(code) = &place.code
        && !code.left_out.is_empty()
    {
        text.push_str(&format!(
            "It began without these files, because they look like secrets: {}. ",
            names(&code.left_out, code.more)
        ));
    }
    match (&helper.work, &helper.begins) {
        (Some(work), Some(begins)) if work.files > 0 => {
            text.push_str(&format!(
                "It worked in a copy of its own, and changed {} files there (+{} -{}). Look at it \
                 with: git diff {} {}. Take what you want with your own tools, or leave it to the \
                 user, who can bring it in. ",
                work.files,
                work.added,
                work.removed,
                short(begins),
                short(&work.commit),
            ));
        }
        _ => text.push_str("It changed no files that came back. "),
    }
    if let Some(work) = &helper.work
        && !work.left_out.is_empty()
    {
        text.push_str(&format!(
            "These files stayed in its copy, because they look like secrets: {}. ",
            names(&work.left_out, work.more)
        ));
    }
    if answer.trim().is_empty() {
        text.push_str("It said nothing.");
    } else {
        text.push_str(&format!("Its answer:\n\n{}", super::end_of(answer)));
    }
    Answer::ok(text)
}

fn names(all: &[String], more: usize) -> String {
    let mut text = all.join(", ");
    if more > 0 {
        text.push_str(&format!(" and {more} more"));
    }
    text
}

impl Conversation {
    /// Starts a helper, or gives another task to one. Answers at once, so that the agent can go on.
    pub(super) async fn ask_for_helper(&mut self, call: HelperCall) -> Told {
        let HelperCall {
            title,
            task,
            agent,
            model,
            server,
            project,
            helper,
            there,
        } = call;
        let title = shorten(visible_line(title.trim()).into_owned(), MAX_TITLE);
        if title.is_empty() {
            return wrong("Write a short title for the user");
        }
        if task.trim().is_empty() || task.contains('\0') || task.chars().count() > MAX_TASK {
            return wrong(format!(
                "Write a task with at most {MAX_TASK} characters. The helper knows nothing else"
            ));
        }
        let Some(session) = self.agents.session(&self.id) else {
            return wrong("This session is gone");
        };
        if session.settled {
            return wrong("The user has settled this session, so no helper starts for it");
        }
        let (top, deep) = helpers::above(&self.agents, &self.id);
        if deep >= MAX_DEEP {
            return wrong("You work for a helper yourself, so you can't start one");
        }
        let started = match helper {
            Some(id) if agent.is_some() || model.is_some() || server.is_some() => {
                return wrong(format!(
                    "The helper {id} keeps its agent, its model and its server. Leave them out"
                ));
            }
            Some(id) => self.again(&id, title).await,
            None => {
                let wanted = (agent.as_deref(), model);
                let server = server.map(|server| (server, there));
                self.new_helper(&session, title, wanted, server, project)
                    .await
            }
        };
        let started = match started {
            Ok(started) => started,
            Err(problem) => return wrong(problem),
        };
        let Started {
            place,
            options,
            handed,
            last,
            project,
            model,
        } = started;
        // Another server looks at its own limits.
        if place.server.is_none()
            && let Err(problem) = self.agents.no_helpers().await
        {
            return wrong(problem);
        }
        let server = place.server.as_ref().map(|server| server.machine.clone());
        let task = Task {
            command: task,
            names: Vec::new(),
            environment: Environment::Development,
            folder: PathBuf::new(),
            write: None,
            server: server.map(|machine| (machine, project.clone())),
            helper: Some(handed),
        };
        let same = |open: &&OpenCommand| open.task == task;
        if let Some(open) = self.requests.commands.iter().find(same) {
            return now(begun(&open.row_id, &open.place));
        }
        // Everything that leaves, and also here, because a secret never belongs into a text.
        let words = format!("{}\n{}", task.command, title_of(&place));
        let checked = match place.server {
            Some(_) => check_for_link(&self.agents, words).await,
            None => check_command(&self.agents, words).await,
        };
        if let Err(problem) = checked {
            return wrong(problem);
        }
        let Some(working) = self.agents.helping.enter(&top) else {
            return wrong(format!(
                "{MAX_AT_ONCE} helpers work for this session already, which is the limit. Wait \
                 until one has ended"
            ));
        };
        if let Err(answer) = self.requests.count_time() {
            return now(answer);
        }
        let row_id = row_id(COMMAND);
        let mut open = self.opened(row_id.clone(), task, place);
        open.working = Some(working);
        self.transcript
            .open_own(row_id.clone(), open.body(CommandState::Running), None);
        match open.place.server.clone() {
            Some(server) => {
                if let Err(problem) = self.send_helper(&open, &server, model, last).await {
                    self.end_command(
                        &row_id,
                        CommandState::Cancelled,
                        None,
                        Some(problem.clone()),
                    );
                    return wrong(problem);
                }
            }
            None => self.start_helper(&open, options),
        }
        let told = now(begun(&row_id, &open.place));
        self.requests.commands.push(open);
        told
    }

    async fn new_helper(
        &self,
        session: &Session,
        title: String,
        (agent, model): (Option<&str>, Option<String>),
        server: Option<(String, Option<AgentThere>)>,
        project: Option<String>,
    ) -> Result<Started, String> {
        let mut helper = Helper {
            title: title.clone(),
            agent: String::new(),
            name: String::new(),
            model: model.clone(),
            session: None,
            begins: None,
            waits: false,
            withheld: false,
            work: None,
        };
        let mut place = Place::default();
        let mut options = Chosen::new();
        let mut value = None;
        match server {
            Some((server, there)) => {
                let links = self.agents.links.get().cloned();
                let links = links.ok_or("ADE is starting. Try again")?;
                let target = links.target(&server).await?;
                let there =
                    there.ok_or("Name the agent there. Call list_agents with the server")?;
                (helper.agent, helper.name) = (there.id, there.name);
                (helper.model, value) = there.model.unzip();
                place.server = Some(OnServer {
                    machine: target.machine,
                    name: target.name,
                    stage: Stage::Sends,
                    session: None,
                });
            }
            None if project.is_some() => {
                return Err(
                    "A helper on this server works in this project. Name a server, or leave the \
                     project out"
                        .to_owned(),
                );
            }
            None => {
                let wanted =
                    helpers::choose(&self.agents, session, agent, model.as_deref()).await?;
                (helper.agent, helper.name) = (wanted.agent, wanted.name);
                (helper.model, options) = (wanted.model, wanted.options);
            }
        }
        let handed = Handed {
            title,
            agent: helper.agent.clone(),
            model: helper.model.clone(),
            again: None,
        };
        place.helper = Some(helper);
        Ok(Started {
            place,
            options,
            handed,
            model: value,
            last: None,
            project,
        })
    }

    /// The helper of an earlier task of this session, for another one.
    async fn again(&self, id: &str, title: String) -> Result<Started, String> {
        const UNKNOWN: &str = "This session has no helper with this id";
        let row_id = format!("{COMMAND}-{}", shown_id(id));
        let num = self.agents.store.session_num(&self.id).unwrap_or_default();
        let wanted = row_id.clone();
        let read = self
            .agents
            .store
            .read(move |conn| Ok(read_body(conn, num, &wanted).ok()));
        let body = read.await.map_err(|error| {
            log(format_args!("{}: cannot read a helper: {error:#}", self.id));
            "ADE cannot read this helper. Try again"
        })?;
        let Some(RowBody::Command { place, .. }) = body else {
            return Err(UNKNOWN.to_owned());
        };
        let Place { helper, server, .. } = *place;
        let old = helper.ok_or(UNKNOWN)?;
        let far = server.as_ref().and_then(|server| server.session.clone());
        let session = if server.is_some() {
            far
        } else {
            old.session.clone()
        };
        let session = session.ok_or("This helper did not begin. Start another one")?;
        let works = |open: &OpenCommand| {
            let server = open.place.server.as_ref();
            let far = server.and_then(|server| server.session.as_ref());
            let here = open.place.helper.as_ref().and_then(|h| h.session.as_ref());
            open.row_id == row_id || far.or(here) == Some(&session)
        };
        if self.requests.commands.iter().any(works) {
            return Err("This helper still works. Wait for it, or start another one".to_owned());
        }
        let last = old.work.as_ref().map(|work| work.commit.clone());
        let last = last.or(old.begins);
        let handed = Handed {
            title: title.clone(),
            agent: old.agent.clone(),
            model: old.model.clone(),
            again: Some(session.clone()),
        };
        Ok(Started {
            place: Place {
                server: server.map(|server| OnServer {
                    stage: Stage::Prepares,
                    ..server
                }),
                helper: Some(Helper {
                    title,
                    agent: old.agent,
                    name: old.name,
                    model: old.model,
                    session: old.session,
                    begins: None,
                    waits: false,
                    withheld: false,
                    work: None,
                }),
                ..Place::default()
            },
            options: Chosen::new(),
            handed,
            model: None,
            last: last.map(|last| (session, last)),
            project: None,
        })
    }

    fn start_helper(&self, open: &OpenCommand, options: Chosen) {
        let Some(helper) = open.place.helper.clone() else {
            return;
        };
        let (row_id, tell) = (open.row_id.clone(), self.requests.tell.clone());
        let news = {
            let (row_id, tell) = (row_id.clone(), tell.clone());
            move |helper: Helper, code: Option<Box<SentCode>>| {
                let _ = tell.send(News::Helper {
                    row_id: row_id.clone(),
                    helper: Box::new(helper),
                    code,
                });
            }
        };
        let job = helpers::Job {
            agents: self.agents.clone(),
            asker: self.id.clone(),
            helper,
            options,
            task: open.task.command.clone(),
            stop: open.stop.clone(),
        };
        // Tracked, so that the server waits for it to end.
        self.agents.tasks.spawn(async move {
            let outcome = helpers::run(job, news).await;
            let _ = tell.send(News::Ended {
                row_id,
                done: Done {
                    exit_code: None,
                    ms: Some(outcome.ms),
                    hidden: 0,
                    output: outcome.answer,
                    stopped: outcome.stopped,
                },
                refused: outcome.refused,
                problem: outcome.problem,
            });
        });
    }

    /// Hands it to an agent of another server.
    async fn send_helper(
        &self,
        open: &OpenCommand,
        server: &OnServer,
        model: Option<String>,
        last: Option<(String, String)>,
    ) -> Result<(), String> {
        let links = self.agents.links.get().cloned();
        let links = links.ok_or("ADE is starting. Try again")?;
        let target = links.target(&server.machine).await?;
        let Some((helper, (_, project))) = open.place.helper.clone().zip(open.task.server.clone())
        else {
            return Ok(());
        };
        let hands = away::Hands {
            agent: helper.agent.clone(),
            model,
            title: helper.title.clone(),
            again: last,
        };
        self.go_away(open, links, target, project, Some(hands));
        Ok(())
    }

    /// More is known about a helper.
    pub(super) fn learned(
        &mut self,
        row_id: String,
        helper: Box<Helper>,
        code: Option<Box<SentCode>>,
    ) {
        let mut open = self.requests.commands.iter_mut();
        let Some(open) = open.find(|open| open.row_id == row_id) else {
            return;
        };
        open.place.helper = Some(Helper::clone(&helper));
        if let Some(code) = code {
            open.place.code = Some(SentCode::clone(&code));
            self.transcript.went_on(EventBody::CommandAway {
                row_id: row_id.clone(),
                stage: Stage::Runs,
                session: None,
                code: Some(code),
            });
        }
        self.transcript
            .went_on(EventBody::Helper { row_id, helper });
        self.save();
    }

    // ---- From another server ----

    /// The task of an agent of another server, for the agent of this session.
    pub(super) async fn ask_helper(&mut self, call: LinkedCall, helper: Helper) -> Told {
        if !self.queue.messages.is_empty() || self.from_link.is_some() {
            return wrong("This helper still works");
        }
        self.user_stops = false;
        let count = call.command.chars().count();
        if call.command.trim().is_empty() || call.command.contains('\0') || count > MAX_TASK {
            return wrong("That server cannot read this task");
        }
        if let Err(answer) = self.requests.count_time() {
            return now(answer);
        }
        if call.allowed {
            self.from_link = Some(FromLink {
                end: call.end,
                full: true,
            });
            self.hand_over(call.command);
            // The one that follows it looks at what is saved.
            return match self.save_now().await {
                Ok(()) => now(Answer::ok("")),
                Err(problem) => wrong(problem),
            };
        }
        let task = Task {
            command: call.command,
            names: Vec::new(),
            environment: Environment::Development,
            folder: PathBuf::new(),
            write: None,
            server: None,
            helper: Some(Handed {
                title: helper.title.clone(),
                agent: helper.agent.clone(),
                model: helper.model.clone(),
                again: None,
            }),
        };
        let place = Place {
            code: Some(call.code),
            helper: Some(helper),
            ..Place::default()
        };
        let row_id = row_id(COMMAND);
        let mut open = self.opened(row_id.clone(), task, place);
        open.stop = call.end.child_token();
        let told = open.wait();
        self.transcript.open_own(
            row_id,
            open.body(CommandState::Waiting),
            Some(Waiting::Command),
        );
        self.requests.commands.push(open);
        told
    }

    /// The user here said yes to the task.
    pub(super) fn begin_for_link(&mut self, open: OpenCommand) {
        self.from_link = Some(FromLink {
            end: open.stop.clone(),
            full: false,
        });
        // One commit with the end of the card, so that nobody sees a session without work.
        self.end_command(&open.row_id, CommandState::Done, None, None);
        self.hand_over(open.task.command);
        for waiter in open.waiters {
            let _ = waiter.send(Answer::ok(""));
        }
    }

    fn hand_over(&mut self, text: String) {
        self.queue.messages.push(Queued {
            id: crate::random_id(),
            text,
            images: Vec::new(),
            files: Vec::new(),
            named: Vec::new(),
            comments: Vec::new(),
            when: When::AfterTurn,
            from: Some(Author::Asker),
            outside: None,
        });
        self.queue.paused = false;
        self.halted = false;
        self.queue_changed = true;
    }

    /// The agent has just read how a helper ended, so it needs no message.
    pub(super) fn forget_end(&mut self, row_id: &str, place: &Place) {
        let news = match &place.helper {
            Some(helper) => ended(row_id, helper),
            None => has_ended(row_id),
        };
        if self.queue.messages.iter().any(|m| is_news(m, &news)) {
            self.forget_news(&news);
        }
    }
}

/// What is known before a helper starts.
struct Started {
    place: Place,
    options: Chosen,
    handed: Handed,
    /// The session of a helper on another server, and its last commit that is here.
    last: Option<(String, String)>,
    project: Option<String>,
    /// What the other server calls the model.
    model: Option<String>,
}

fn title_of(place: &Place) -> &str {
    place.helper.as_ref().map_or("", |helper| &helper.title)
}

/// What the agent hears at once.
fn begun(row_id: &str, place: &Place) -> Answer {
    let id = shown_id(row_id);
    Answer::ok(format!(
        "The helper \"{}\" begins. Its id is {id}. It has a copy of its own of your code, so go on \
         with your part. Call command_result with this id to wait for its end. When you have \
         nothing else to do, end your turn: ADE sends you a message when it has ended",
        title_of(place)
    ))
}
