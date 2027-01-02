//! The commands of the project that run by themselves: in a new copy before the agent gets its first
//! message, and after the user has settled the session. `docs/project-commands.md` is the contract.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::oneshot;

use super::{Conversation, End, Next};
use crate::agents::Command;
use crate::describe::visible_line;
use crate::model::{Environment, Level, Session, Status};
use crate::project_commands::{self, Known, When};
use crate::run::{self, Done, Job};
use crate::secret::Secret;
use crate::store::{self, Work};
use crate::variables::Kind;
use crate::{copies, files, log};

const PREPARE_TIME: Duration = Duration::from_secs(30 * 60);
const CLEAN_TIME: Duration = Duration::from_secs(10 * 60);

/// What ran, for the agent.
#[derive(Default)]
struct Ran {
    lines: Vec<String>,
    not_allowed: usize,
    broken: bool,
    stopped: bool,
}

impl Conversation {
    /// Runs the commands for a new copy, if that did not happen yet.
    pub(super) async fn prepare(&mut self) -> Result<(), End> {
        if self.prepare.as_deref() != Some("") {
            return Ok(());
        }
        let ran = self.run_those(When::NewCopy, PREPARE_TIME).await?;
        // Also after a stop: the user does not want to wait for them again.
        self.prepare = ran.for_agent();
        self.queue_work(Work {
            prepared: Some(self.prepare.clone()),
            ..Work::default()
        });
        if ran.stopped {
            self.stop_early();
            return Err(End::Stopped);
        }
        Ok(())
    }

    /// The agent knows now what ran in its copy, and that the user went back.
    pub(super) fn has_heard(&mut self) {
        if self.back.take().is_some() {
            self.queue_work(Work {
                back: Some(None),
                ..Work::default()
            });
        }
        if self.prepare.take().is_some() {
            self.queue_work(Work {
                prepared: Some(None),
                ..Work::default()
            });
        }
    }

    /// Runs the commands that clean up. A message that comes meanwhile waits.
    pub(super) async fn clean_up(&mut self) -> Result<(), End> {
        let is_over = |session: Session| {
            session.settled && session.status == Status::Done && cleans_up(&session)
        };
        // Another one that settled it at the same time can have done this.
        let num = self.agents.store.session_num(&self.id).unwrap_or_default();
        let has_to = self
            .agents
            .store
            .read(move |conn| store::has_to_clean(conn, num));
        if !self.agents.session(&self.id).is_some_and(is_over) || !matches!(has_to.await, Ok(true))
        {
            return Ok(());
        }
        let ran = self.run_those(When::Settle, CLEAN_TIME).await?;
        if ran.stopped {
            self.pause();
            self.save();
        }
        let work = Work {
            cleaned: true,
            ..Work::default()
        };
        // Before the next one looks.
        if let Ok(saved) = self.agents.store.save(&self.id, work) {
            let _ = saved.await;
        }
        Ok(())
    }

    async fn run_those(&mut self, when: When, time: Duration) -> Result<Ran, End> {
        let mut ran = Ran::default();
        let session = self.agents.session(&self.id);
        let project = self.agents.project_of(&self.id);
        let Some((folder, project)) = session.and_then(|one| one.folder).zip(project) else {
            return Ok(ran);
        };
        let known = match project_commands::of(&self.agents, &project).await {
            Ok(known) => known,
            Err(error) => {
                log(format_args!("{}: cannot read commands: {error:#}", self.id));
                let text = "ADE cannot read the commands of this project, so none ran";
                self.transcript.notice(Level::Error, text);
                self.save();
                return Ok(ran);
            }
        };
        let at = match when {
            When::Settle => "to clean up",
            _ => "in this new copy",
        };
        if let Some(problem) = &known.problem {
            ran.broken = true;
            let text = format!("The commands of the repository did not run {at}. {problem}");
            self.transcript.notice(Level::Error, text);
        }
        let (allowed, others): (Vec<_>, Vec<_>) =
            known.into_those(when).partition(|one| one.allowed);
        self.tell_not_allowed(&mut ran, others.len(), at);
        if allowed.is_empty() {
            return Ok(ran);
        }
        let top = match project_commands::top_of(&self.agents, &folder, &project).await {
            Ok(top)
                if when == When::Settle && copies::others_work(&self.agents, &top, &self.id) =>
            {
                Err("another session still works in this copy".to_owned())
            }
            top => top,
        };
        let top = match top {
            Ok(top) => top,
            Err(problem) => {
                let text = format!("The commands of this project did not run {at}: {problem}");
                self.transcript.notice(Level::Error, text);
                self.save();
                return Ok(ran);
            }
        };
        for command in allowed {
            // The ones before it can take long, and the user can take a yes back meanwhile.
            let known = project_commands::of(&self.agents, &project).await;
            let still = known.is_ok_and(|known| {
                let mut those = known.into_those(when);
                those.any(|one| {
                    one.allowed && one.id == command.id && one.command == command.command
                })
            });
            if !still {
                self.tell_not_allowed(&mut ran, 1, at);
                continue;
            }
            let verb = match when {
                When::Settle => "Clean up",
                _ => "Prepare",
            };
            let line = visible_line(&command.command).into_owned();
            // The one after the work comes with its end, because nothing closes a row that the end
            // of the server leaves open in a session that is done.
            let open = (when != When::Settle).then(|| self.transcript.begin_step(verb, &line));
            self.save();
            let done = match self.job(&command, top.clone(), &project, time).await {
                Ok(job) => self.run_one(job).await?,
                Err(problem) => Done {
                    exit_code: None,
                    ms: None,
                    hidden: 0,
                    output: problem,
                    stopped: false,
                },
            };
            let row = open.unwrap_or_else(|| self.transcript.begin_step(verb, &line));
            let how = how(&done);
            self.transcript.end_step(row, &done, &how);
            self.save();
            ran.lines.push(format!("- `{line}`: {how}"));
            if done.stopped {
                ran.stopped = true;
                break;
            }
        }
        Ok(ran)
    }

    /// Without their names, because this also reaches agents, and nobody has looked at those words.
    fn tell_not_allowed(&mut self, ran: &mut Ran, count: usize, at: &str) {
        ran.not_allowed += count;
        if count > 0 {
            let (what, them) = match count {
                1 => ("1 command of this project".to_owned(), "it"),
                _ => (format!("{count} commands of this project"), "them"),
            };
            let text = format!("{what} did not run {at}, because nobody allowed {them} yet");
            self.transcript.notice(Level::Info, text);
        }
        self.save();
    }

    /// An error is for the user to read.
    async fn job(
        &self,
        command: &Known,
        top: PathBuf,
        project: &str,
        time: Duration,
    ) -> Result<Job, String> {
        let in_use = self.agents.in_use.command(&top);
        let in_use = in_use.ok_or("ADE is deleting the folder of this session")?;
        let folder = files::open_inside(&top, Path::new(""))
            .map_err(|error| format!("ADE cannot open the folder: {error}"))?;
        let variables = self
            .agents
            .variables
            .usable(Some(project.to_owned()), Environment::Development);
        let variables = variables.await.map_err(|error| {
            log(format_args!(
                "{}: cannot read variables: {error:#}",
                self.id
            ));
            "ADE cannot read the variables of this project"
        })?;
        let plain = variables
            .into_iter()
            .filter(|(_, usable)| usable.kind == Kind::Plain && !usable.unseen)
            .filter_map(|(name, usable)| Some((name, usable.value?)));
        let own = (
            project_commands::PROJECT.to_owned(),
            Arc::new(Secret::new(project.to_owned())),
        );
        Ok(Job {
            command: command.command.clone(),
            folder,
            path: top,
            plain: plain.chain([own]).collect(),
            secrets: Vec::new(),
            stop: self.agents.stop.child_token(),
            time,
            in_use,
        })
    }

    /// Waits for the end of a command, and does meanwhile what the user wants.
    async fn run_one(&mut self, job: Job) -> Result<Done, End> {
        let stop = job.stop.clone();
        // Nothing goes on when this ends early, such as after an error while saving.
        let _end = job.stop.clone().drop_guard();
        let (tell, mut done) = oneshot::channel();
        // Tracked, so that the server waits for the command to end.
        self.agents.tasks.spawn(async move {
            let _ = tell.send(run::run(job).await);
        });
        loop {
            tokio::select! {
                biased;
                done = &mut done => return match done {
                    // The end of the server stopped it, and not the user. So the next one runs it again.
                    Ok(done) if done.stopped && self.agents.stop.is_cancelled() => Err(End::Closing),
                    done => done.map_err(|_| End::Closing),
                },
                next = self.next(None) => match next? {
                    Next::Command(Command::Stop) => stop.cancel(),
                    Next::Command(command) => self.obey(command).await?,
                    Next::Message(message, bytes) => self.follow(message, bytes).await?,
                    Next::TimeIsUp => {}
                },
            }
        }
    }
}

/// Whether commands run after the user settles a session: only in a copy that ADE made for the user
/// or a schedule.
pub fn cleans_up(session: &Session) -> bool {
    session.live && session.worktree && session.link.is_none() && session.asker.is_none()
}

fn how(done: &Done) -> String {
    match done.exit_code {
        _ if done.stopped => "stopped".to_owned(),
        Some(0) => "ended well".to_owned(),
        Some(code) => format!("exit {code}"),
        None => "failed".to_owned(),
    }
}

impl Ran {
    fn for_agent(&self) -> Option<String> {
        let mut text = String::new();
        if !self.lines.is_empty() {
            text.push_str(
                "ADE ran commands of this project in this new copy, before this message. They ran \
                 in its top folder:\n",
            );
            text.push_str(&self.lines.join("\n"));
            text.push('\n');
        }
        if self.not_allowed > 0 {
            text.push_str(&match self.not_allowed {
                1 => "The project has 1 more command for a new copy. It did not run".to_owned(),
                many => {
                    format!("The project has {many} more commands for a new copy. They did not run")
                }
            });
            text.push_str(", because the user has not allowed that yet.\n");
        }
        if self.broken {
            text.push_str("The project has a file with commands for a new copy, with a mistake in it. They did not run.\n");
        }
        (!text.is_empty()).then(|| text.trim_end().to_owned())
    }
}
