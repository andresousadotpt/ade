//! Commands that have to do with another server: those that go there, and those that came from
//! there. `docs/links.md` is the contract.

use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tokio::sync::watch;

use super::{
    COMMAND, Conversation, DELETING, MAX_COMMAND, News, OpenCommand, RUN_TIME, Task, Values,
    inside, now, shown_command, shown_id, wrong,
};
use crate::checks::judge;
use crate::copies::Running;
use crate::describe::visible_line;
use crate::exposed::check_for_link;
use crate::files;
use crate::links::{self, LinkedCall, away};
use crate::log;
use crate::mcp::{AwayCall, RunThere, Told, WriteThere};
use crate::model::{
    Cautions, CommandState, Environment, EventBody, Helper, OnServer, Place, SentCode, Stage,
    Waiting,
};
use crate::run::{self, Done, Job};
use crate::shared::Target;
use crate::transcript::row_id;

/// How much can be written into a file, in characters. The user reads it on the card.
const MAX_WRITTEN: usize = 4_000;

/// An error is for whoever asked.
fn check_text(text: &str, is_file: bool) -> Result<(), String> {
    if !is_file && text.trim().is_empty() {
        return Err("Write a command".to_owned());
    }
    if text.contains('\0') {
        return Err("This text cannot contain a zero character".to_owned());
    }
    let (most, what) = match is_file {
        true => (MAX_WRITTEN, "The text"),
        false => (MAX_COMMAND, "The command"),
    };
    if text.chars().count() > most {
        return Err(format!(
            "{what} is longer than {most} characters, which is too much for the user to read"
        ));
    }
    Ok(())
}

fn file_inside(top: &Path, path: &str) -> Result<PathBuf, String> {
    inside(top, path)
        .filter(|path| path.file_name().is_some())
        .ok_or_else(|| "The path must be of a file inside the project".to_owned())
}

/// What the agent reads about something on another server.
pub(super) fn told(place: &Place, result: &str) -> String {
    let Some(server) = &place.server else {
        return result.to_owned();
    };
    let mut text = format!("On {}, with ", server.name);
    if let Some(code) = &place.code {
        let commit = &code.commit[..code.commit.len().min(7)];
        text.push_str(&format!("the code at {commit}"));
        match code.uncommitted {
            0 => {}
            1 => text.push_str(" and 1 file that was not committed"),
            count => text.push_str(&format!(" and {count} files that were not committed")),
        }
        text.push_str(". ");
        if !code.left_out.is_empty() {
            text.push_str("These files stayed here, because they look like secrets: ");
            text.push_str(&code.left_out.join(", "));
            if code.more > 0 {
                text.push_str(&format!(" and {} more", code.more));
            }
            text.push_str(". ");
        }
    }
    match &place.write {
        Some(file) => text.push_str(&format!("ADE wrote {file}.")),
        None => text.push_str(result),
    }
    text
}

impl Conversation {
    // ---- For another server ----

    pub(super) async fn ask_away(&mut self, call: AwayCall) -> Told {
        let (server, project, command, folder, write) = match call {
            AwayCall::Run(RunThere {
                server,
                shell_command,
                project,
                folder,
            }) => (server, project, shell_command, folder, None),
            AwayCall::Write(WriteThere {
                server,
                path,
                text,
                project,
            }) => (server, project, text, None, Some(path)),
        };
        if let Err(problem) = check_text(&command, write.is_some()) {
            return wrong(problem);
        }
        let Some(top) = self.session_folder() else {
            return wrong("This session has no folder");
        };
        let write = write.map(|path| file_inside(&top, &path)).transpose();
        let write = match write {
            Ok(write) => write,
            Err(problem) => return wrong(problem),
        };
        let Some(folder) = inside(&top, &folder.unwrap_or_default()) else {
            return wrong("The folder must be inside the folder of this session");
        };
        let Some(links) = self.agents.links.get().cloned() else {
            return wrong("ADE is starting. Try again");
        };
        let target = match links.target(&server).await {
            Ok(target) => target,
            Err(problem) => return wrong(problem),
        };
        let task = Task {
            command,
            names: Vec::new(),
            environment: Environment::Development,
            folder,
            write,
            server: Some((target.machine.clone(), project.clone())),
            helper: None,
        };
        let same = |open: &&mut OpenCommand| open.task == task;
        if let Some(open) = self.requests.commands.iter_mut().find(same) {
            return open.wait();
        }
        // A secret never goes over a link.
        let file = task.write.as_deref().unwrap_or(Path::new("")).display();
        let all = format!("{}\n{file}\n{}", task.command, task.folder.display());
        if let Err(problem) = check_for_link(&self.agents, all).await {
            return wrong(problem);
        }
        if let Err(answer) = self.requests.count() {
            return now(answer);
        }
        let place = Place {
            write: task.write.as_deref().map(shown_path),
            server: Some(OnServer {
                machine: target.machine.clone(),
                name: target.name.clone(),
                stage: Stage::Sends,
                session: None,
            }),
            check: task.write.is_none().then(|| judge(&task.command)).flatten(),
            ..Place::default()
        };
        let row_id = row_id(COMMAND);
        let mut open = self.opened(row_id.clone(), task, place);
        let told = open.wait();
        self.transcript
            .open_own(row_id.clone(), open.body(CommandState::Running), None);
        self.go_away(&open, links, target, project, None);
        self.requests.commands.push(open);
        told
    }

    /// Lets it happen on the other server.
    pub(super) fn go_away(
        &self,
        open: &OpenCommand,
        links: Arc<links::Links>,
        target: Target,
        project: Option<String>,
        hands: Option<away::Hands>,
    ) {
        let row_id = open.row_id.clone();
        let (tell, runs) = (self.requests.tell.clone(), Arc::clone(&open.runs));
        let news = {
            let (row_id, tell) = (row_id.clone(), tell.clone());
            move |stage: Stage, session: Option<String>, code: Option<Box<SentCode>>| {
                runs.send_replace(stage == Stage::Runs);
                let _ = tell.send(News::Away {
                    row_id: row_id.clone(),
                    stage,
                    session,
                    code,
                });
            }
        };
        let job = away::Job {
            agents: Arc::clone(&self.agents),
            links,
            session: self.id.clone(),
            target,
            project,
            command: open.task.command.clone(),
            write: open.task.write.as_deref().map(path_text),
            folder: path_text(&open.task.folder),
            hands,
            stop: open.stop.clone(),
            id: shown_id(&open.row_id).to_owned(),
        };
        let helper = open.place.helper.clone();
        self.agents.tasks.spawn(async move {
            let mut outcome = away::run(job, news).await;
            if let Some((helper, did)) = helper.zip(outcome.helper.take()) {
                let _ = tell.send(News::Helper {
                    row_id: row_id.clone(),
                    helper: Box::new(Helper {
                        begins: did.begins,
                        work: did.work,
                        ..helper
                    }),
                    code: None,
                });
            }
            let done = Done {
                exit_code: outcome.exit_code,
                ms: outcome.ms,
                hidden: outcome.hidden,
                output: outcome.output,
                stopped: outcome.stopped,
            };
            let _ = tell.send(News::Ended {
                row_id,
                done,
                refused: outcome.refused,
                problem: outcome.problem,
            });
        });
    }

    /// Something on another server went on.
    pub(super) fn went_on(
        &mut self,
        row_id: String,
        stage: Stage,
        session: Option<String>,
        code: Option<Box<SentCode>>,
    ) {
        let mut open = self.requests.commands.iter_mut();
        let Some(open) = open.find(|open| open.row_id == row_id) else {
            return;
        };
        if let Some(code) = &code {
            open.place.code = Some(SentCode::clone(code));
        }
        self.transcript.went_on(EventBody::CommandAway {
            row_id,
            stage,
            session,
            code,
        });
        self.save();
    }

    // ---- From another server ----

    /// Its rule was looked at, and the code is in the folder.
    pub(super) async fn ask_linked(&mut self, call: LinkedCall) -> Told {
        if !self.is_linked() || !self.requests.commands.is_empty() {
            return wrong("That server still does the last task of this session");
        }
        // A stop was for what came before.
        self.user_stops = false;
        if let Err(problem) = check_text(&call.command, call.write.is_some()) {
            return wrong(problem);
        }
        let write = call.write.map(|path| file_inside(Path::new("/"), &path));
        let write = match write.transpose() {
            Ok(write) => write,
            Err(problem) => return wrong(problem),
        };
        let folder = match files::relative(&call.folder) {
            Some(folder) => folder,
            None => return wrong("The folder must be inside the project"),
        };
        let task = Task {
            command: call.command,
            names: Vec::new(),
            environment: Environment::Development,
            folder,
            write,
            server: None,
            helper: None,
        };
        if let Err(problem) = self.open_folder(&task) {
            return wrong(problem);
        }
        let values = match self.values(&task).await {
            Ok(values) => values,
            Err(problem) => return wrong(problem),
        };
        if let Err(answer) = self.requests.count() {
            return now(answer);
        }
        let again = !call.allowed && call.remember.is_some() && task.write.is_none();
        let place = Place {
            write: task.write.as_deref().map(shown_path),
            code: Some(call.code),
            again,
            ..Place::default()
        };
        let row_id = row_id(COMMAND);
        let mut open = self.opened(row_id.clone(), task, place);
        open.stop = call.end.child_token();
        open.remember = call.remember.filter(|_| again);
        let told = open.wait();
        if call.allowed
            && let Err(problem) = self.start(&open, values).await
        {
            return wrong(problem);
        }
        let (state, waits) = match call.allowed {
            true => (CommandState::Running, None),
            false => (CommandState::Waiting, Some(Waiting::Command)),
        };
        self.transcript.open_own(row_id, open.body(state), waits);
        self.requests.commands.push(open);
        told
    }

    pub(super) fn opened(&self, row_id: String, task: Task, place: Place) -> OpenCommand {
        OpenCommand {
            row_id,
            task,
            place,
            unseen: Vec::new(),
            waiters: Vec::new(),
            runs: Arc::new(watch::Sender::new(false)),
            stop: self.agents.stop.child_token(),
            remember: None,
            working: None,
        }
    }

    /// Notes a yes that counts for the next time, too. Without the note, it asks again.
    pub(super) async fn remember(&self, open: &OpenCommand) {
        let Some(whose) = open.remember.clone() else {
            return;
        };
        let (command, folder) = (open.task.command.clone(), path_text(&open.task.folder));
        let noted = links::remember(
            &self.agents.store,
            whose,
            command,
            folder,
            open.stop.clone(),
        )
        .await;
        if let Err(error) = noted {
            log(format_args!("{}: cannot note a yes: {error:#}", self.id));
        }
    }

    pub(super) fn run_without_secrets(
        &self,
        open: &OpenCommand,
        values: Values,
        folder: OwnedFd,
        path: PathBuf,
        in_use: Arc<Running>,
    ) {
        let job = Job {
            command: open.task.command.clone(),
            folder,
            path,
            plain: values.plain,
            secrets: Vec::new(),
            stop: open.stop.clone(),
            time: RUN_TIME,
            in_use,
        };
        let (row_id, tell) = (open.row_id.clone(), self.requests.tell.clone());
        // Tracked, so that the server waits for the command to end.
        self.agents.tasks.spawn(async move {
            let done = run::run(job).await;
            let _ = tell.send(News::ended(row_id, done));
        });
        open.runs.send_replace(true);
    }

    /// Writes a file that the user or the rule allowed.
    pub(super) fn write(&self, open: &OpenCommand, file: &Path) -> Result<(), String> {
        let top = self.session_folder().ok_or("This session has no folder")?;
        let in_use = self.agents.in_use.command(&top).ok_or(DELETING)?;
        let (file, text) = (file.to_owned(), open.task.command.clone());
        let (row_id, tell) = (open.row_id.clone(), self.requests.tell.clone());
        self.agents.tasks.spawn(async move {
            let write = move || files::write_inside(&top, &file, text.as_bytes());
            let written = tokio::task::spawn_blocking(write).await;
            drop(in_use);
            let problem = match written {
                Ok(Ok(())) => None,
                Ok(Err(error)) => Some(format!("ADE cannot write this file: {error}")),
                Err(_) => Some("ADE cannot write this file".to_owned()),
            };
            let done = Done {
                exit_code: None,
                ms: Some(0),
                hidden: 0,
                output: String::new(),
                stopped: false,
            };
            let _ = tell.send(News::Ended {
                row_id,
                done,
                refused: false,
                problem,
            });
        });
        open.runs.send_replace(true);
        Ok(())
    }
}

impl OpenCommand {
    pub(super) fn body(&self, state: CommandState) -> EventBody {
        let nothing = Values::default();
        EventBody::Command {
            row_id: self.row_id.clone(),
            command: shown_command(&self.task, &nothing),
            names: Vec::new(),
            environment: self.task.environment,
            folder: shown_path(&self.task.folder),
            state,
            cautions: Cautions::default(),
            place: Box::new(self.place.clone()),
        }
    }
}

fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn shown_path(path: &Path) -> String {
    visible_line(&path.to_string_lossy()).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_should_be_inside_the_project() {
        let good = |path: &str| file_inside(Path::new("/p"), path).ok();
        assert_eq!(good("web/.env.test"), Some("web/.env.test".into()));
        assert_eq!(good("./a"), Some("a".into()));
        assert_eq!(good("/p/a"), Some("a".into()));
        for bad in [
            "/etc/hosts",
            "",
            ".",
            "..",
            "a/../../b",
            ".git/config",
            "a\0",
        ] {
            assert_eq!(good(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_agent_should_hear_where_it_was_and_with_which_code() {
        let code = SentCode {
            commit: "0123456789".repeat(4),
            uncommitted: 2,
            left_out: vec![".env".to_owned()],
            more: 1,
        };
        let mut place = Place {
            server: Some(OnServer {
                machine: "m".to_owned(),
                name: "mac-mini".to_owned(),
                stage: Stage::Runs,
                session: None,
            }),
            code: Some(code),
            ..Place::default()
        };
        assert_eq!(
            told(&place, "The command ended."),
            "On mac-mini, with the code at 0123456 and 2 files that were not committed. These \
             files stayed here, because they look like secrets: .env and 1 more. The command \
             ended."
        );
        place.write = Some("web/.env.test".to_owned());
        assert!(told(&place, "x").ends_with("ADE wrote web/.env.test."));
    }
}
