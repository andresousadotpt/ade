//! What `ade` in the user's own terminal can ask for. `docs/variables.md` is the contract.
//!
//! An agent works as the same user, so it can ask, too. That is why the program in the terminal
//! gets no value: the user allows each command in the app, this server runs it, and only its output
//! comes back, through the filter.

use std::collections::VecDeque;
use std::convert::Infallible;
use std::fs::Permissions;
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::header::{AUTHORIZATION, ORIGIN};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use futures_util::stream;
use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::Sha256;
use subtle::ConstantTimeEq;
use tokio::sync::{Semaphore, mpsc, oneshot, watch};

use crate::agents::{lock, project_of};
use crate::describe::{visible_line, visible_text};
use crate::exposed::check_command;
use crate::filter::{Filter, is_removed};
use crate::http::{host_is_local, read_private, refuse};
use crate::model::{Cautions, Environment};
use crate::run::{self, LiveJob, Part};
use crate::secret::Secret;
use crate::store::now_ms;
use crate::variables::{Kind, New, Refusal, Stamp, Usable, Use};
use crate::{App, files, log, project};

/// What `ade` reads to find the server.
pub const FILE: &str = "terminal.json";
/// How many commands can wait for the user, and how many questions there can be in an hour.
const MAX_OPEN: usize = 3;
const MAX_IN_AN_HOUR: usize = 60;
/// The same for secrets that are added. Each one is searched in the changes of all sessions.
const MAX_ADDED: usize = 60;
/// How many commands can run at once, also those that may run again.
const MAX_RUNNING: usize = 8;
const HOUR: Duration = Duration::from_secs(60 * 60);
const MAX_COMMAND: usize = 4_000;
const MAX_NAMES: usize = 20;
const MAX_NONCE: usize = 128;
/// How many parts of the output wait for a slow reader.
const MAX_WAITING: usize = 16;

const NO_ANSWER: &str = "ADE cannot read the variables. Try again";

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    Once,
    /// The same command again, too.
    Again,
    No,
}

/// Everything that the user approves.
#[derive(Clone, PartialEq)]
struct Task {
    command: Vec<String>,
    /// The real path.
    folder: PathBuf,
    project: String,
    names: Vec<String>,
    environment: Environment,
}

/// A command that waits for the user.
#[derive(Clone, Serialize)]
pub struct Waiting {
    id: String,
    at: i64,
    command: String,
    folder: String,
    /// The name for people.
    project: String,
    environment: Environment,
    names: Vec<String>,
    #[serde(skip_serializing_if = "Cautions::is_empty")]
    cautions: Cautions,
}

/// A command that may run again, for as long as its values stay the same.
struct Allowed {
    task: Task,
    stamps: Stamps,
    shown: Waiting,
}

struct Open {
    shown: Waiting,
    answer: oneshot::Sender<Answer>,
}

#[derive(Default)]
struct Asked {
    open: Vec<Open>,
    allowed: Vec<Allowed>,
    /// When something asked, and when a secret was added.
    times: VecDeque<Instant>,
    added: VecDeque<Instant>,
}

impl Asked {
    fn has_room(&self) -> Result<(), String> {
        if self.open.len() < MAX_OPEN {
            Ok(())
        } else {
            Err(format!(
                "{MAX_OPEN} commands wait for an answer in ADE already"
            ))
        }
    }
}

/// Counts one more, unless there were too many in the last hour.
fn count(times: &mut VecDeque<Instant>, most: usize) -> bool {
    times.retain(|time| time.elapsed() < HOUR);
    let may = times.len() < most;
    if may {
        times.push_back(Instant::now());
    }
    may
}

pub struct Terminals {
    token: String,
    /// The folder of the program `ade`, for the user's `PATH`.
    pub programs: PathBuf,
    asked: Mutex<Asked>,
    changes: watch::Sender<u64>,
    running: Semaphore,
}

/// Which values a command had. Plain ones count too, because they can change what it does.
type Stamps = Vec<(String, Stamp)>;

struct Values {
    plain: Vec<(String, Arc<Secret>)>,
    secrets: Vec<(String, Arc<Secret>)>,
    stamps: Stamps,
    cautions: Cautions,
}

impl Terminals {
    /// Writes down how to reach this server, and the program `ade` for the user's shell.
    /// Without a port, the program in the terminal finds no server.
    pub fn open(data: &Path, port: Option<u16>) -> Result<Self> {
        let token = crate::random_hex::<32>()?;
        if let Some(port) = port {
            let about = json!({ "port": port, "token": token }).to_string();
            write(&data.join(FILE), about.as_bytes(), 0o600)?;
        } else if let Err(error) = std::fs::remove_file(data.join(FILE))
            && error.kind() != std::io::ErrorKind::NotFound
        {
            return Err(error).context("cannot take the server away from the terminal");
        }
        let folder = data.join("bin");
        std::fs::create_dir_all(&folder)?;
        std::fs::set_permissions(&folder, Permissions::from_mode(0o700))?;
        let server = crate::own_program::place().context("cannot find this program")?;
        let data = data.canonicalize()?;
        let programs = data.join("bin");
        let quote = |path: &Path| path.to_str().map(quoted).context("a path is not text");
        let script = format!(
            "#!/bin/sh\n# ADE writes this file each time it starts.\nexec {} {} {} \"$@\"\n",
            quote(&server)?,
            crate::shell::COMMAND,
            quote(&data)?,
        );
        write(&folder.join("ade"), script.as_bytes(), 0o700)?;
        Ok(Self {
            token,
            programs,
            asked: Mutex::default(),
            changes: watch::Sender::new(0),
            running: Semaphore::new(MAX_RUNNING),
        })
    }

    /// Changes when another command waits, or one less.
    pub fn changes(&self) -> watch::Receiver<u64> {
        self.changes.subscribe()
    }

    /// What waits, and what may run again.
    pub fn list(&self) -> (Vec<Waiting>, Vec<Waiting>) {
        let asked = lock(&self.asked);
        let waiting = asked.open.iter().map(|open| open.shown.clone());
        let allowed = asked.allowed.iter().map(|allowed| allowed.shown.clone());
        (waiting.collect(), allowed.collect())
    }

    /// The same command has to ask again. False when there is no such one.
    pub fn forget(&self, id: &str) -> bool {
        let mut asked = lock(&self.asked);
        let count = asked.allowed.len();
        asked.allowed.retain(|allowed| allowed.shown.id != id);
        let forgotten = asked.allowed.len() < count;
        drop(asked);
        self.changed();
        forgotten
    }

    /// False when it does not wait any more.
    pub fn answer(&self, id: &str, answer: Answer) -> bool {
        let mut asked = lock(&self.asked);
        let position = asked.open.iter().position(|open| open.shown.id == id);
        let open = position.map(|position| asked.open.remove(position));
        drop(asked);
        self.changed();
        open.is_some_and(|open| open.answer.send(answer).is_ok())
    }

    fn changed(&self) {
        self.changes.send_modify(|count| *count += 1);
    }

    /// Counts a question. An error is for the terminal.
    fn may_ask(&self) -> Result<(), String> {
        let mut asked = lock(&self.asked);
        asked.has_room()?;
        if count(&mut asked.times, MAX_IN_AN_HOUR) {
            Ok(())
        } else {
            Err(format!(
                "Terminals have asked {MAX_IN_AN_HOUR} times in the last hour. That is the limit"
            ))
        }
    }

    /// Shows the command to the user. An error is for the terminal.
    fn ask(&self, shown: Waiting) -> Result<oneshot::Receiver<Answer>, String> {
        let mut asked = lock(&self.asked);
        asked.has_room()?;
        let (answer, answered) = oneshot::channel();
        asked.open.push(Open { shown, answer });
        drop(asked);
        self.changed();
        Ok(answered)
    }
}

/// Takes the question off the screen when nobody waits for the answer any more.
struct Question<'a>(&'a Terminals, String);

impl Drop for Question<'_> {
    fn drop(&mut self) {
        let mut asked = lock(&self.0.asked);
        let count = asked.open.len();
        asked.open.retain(|open| open.shown.id != self.1);
        let gone = asked.open.len() < count;
        drop(asked);
        if gone {
            self.0.changed();
        }
    }
}

/// A new file each time, so that nobody has it open with other rights.
fn write(file: &Path, content: &[u8], mode: u32) -> Result<()> {
    let new = file.with_extension("new");
    let _ = std::fs::remove_file(&new);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true).mode(mode);
    options.open(&new)?.write_all(content)?;
    std::fs::rename(&new, file)?;
    Ok(())
}

/// A command as a shell reads it. A first word such as `A=b` would be a variable there, and here it
/// is a program.
fn line(command: &[String]) -> String {
    let words = command.iter().enumerate().map(|(i, word)| {
        if i == 0 && word.contains('=') {
            in_quotes(word)
        } else {
            quoted(word)
        }
    });
    words.collect::<Vec<_>>().join(" ")
}

fn in_quotes(word: &str) -> String {
    format!("'{}'", word.replace('\'', r"'\''"))
}

/// A word as a shell reads it.
pub fn quoted(word: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "_@%+=:,./-".contains(c);
    if !word.is_empty() && word.chars().all(plain) {
        word.to_owned()
    } else {
        in_quotes(word)
    }
}

pub fn router(app: &Arc<App>) -> Router {
    Router::new()
        .route("/terminal/hello", post(hello))
        .route("/terminal/secret", post(add_secret))
        .route("/terminal/run", post(run_command))
        .with_state(Arc::clone(app))
}

fn check_sender(headers: &HeaderMap) -> Result<(), Response> {
    if !host_is_local(headers) {
        return Err(refuse(StatusCode::FORBIDDEN, "wrong host"));
    }
    // Only browsers send this, and no browser has business here.
    if headers.contains_key(ORIGIN) {
        return Err(refuse(StatusCode::FORBIDDEN, "wrong origin"));
    }
    Ok(())
}

#[derive(Deserialize)]
struct Hello {
    nonce: String,
}

/// Shows that this is the server that wrote the file, before `ade` sends the token or a value.
/// After a crash, something else can listen on the port of the last server.
async fn hello(State(app): State<Arc<App>>, headers: HeaderMap, body: Body) -> Response {
    if let Err(refused) = check_sender(&headers) {
        return refused;
    }
    match read_private::<Hello>(body).await {
        Ok(Hello { nonce }) if nonce.len() <= MAX_NONCE => {
            let proof = proof(&app.terminals.token, &nonce).finalize();
            let proof = crate::hex(&proof.into_bytes());
            Json(json!({ "proof": proof })).into_response()
        }
        Ok(_) => refuse(StatusCode::BAD_REQUEST, "the text is too long"),
        Err(failure) => failure.into_response(),
    }
}

/// What only someone with the token can make out of this text.
pub fn proof(token: &str, nonce: &str) -> Hmac<Sha256> {
    let mut proof = Hmac::new_from_slice(token.as_bytes()).expect("a key can have any length");
    proof.update(b"ade-terminal-1\n");
    proof.update(nonce.as_bytes());
    proof
}

fn check(app: &App, headers: &HeaderMap) -> Result<(), Response> {
    check_sender(headers)?;
    let token = headers.get(AUTHORIZATION);
    let token = token.and_then(|value| value.as_bytes().strip_prefix(b"Bearer "));
    if token.is_some_and(|token| app.terminals.token.as_bytes().ct_eq(token).into()) {
        Ok(())
    } else {
        Err(refuse(StatusCode::UNAUTHORIZED, "wrong or missing token"))
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AddSecret {
    folder: String,
    name: String,
    value: Secret,
    all_projects: bool,
    environment: Option<Environment>,
}

async fn add_secret(State(app): State<Arc<App>>, headers: HeaderMap, body: Body) -> Response {
    if let Err(refused) = check(&app, &headers) {
        return refused;
    }
    let request: AddSecret = match read_private(body).await {
        Ok(request) => request,
        Err(failure) => return failure.into_response(),
    };
    let bad = |problem: &str| refuse(StatusCode::BAD_REQUEST, problem);
    let project = if request.all_projects {
        None
    } else {
        match project_of(&request.folder) {
            Ok(key) => Some(key),
            Err(problem) => return bad(&problem),
        }
    };
    let new = New {
        name: request.name,
        kind: Kind::Secret,
        value: request.value,
        project,
        environment: request.environment,
    };
    if !count(&mut lock(&app.terminals.asked).added, MAX_ADDED) {
        return bad(&format!(
            "Terminals have added {MAX_ADDED} secrets in the last hour. That is the limit. Use \
             Settings, Environment in ADE"
        ));
    }
    match app.agents.variables.add_unseen(new).await {
        Ok(Ok(())) => Json(json!({ "ok": true })).into_response(),
        Ok(Err(Refusal::Bad(problem))) => bad(&problem),
        Ok(Err(Refusal::Exists(names))) => bad(&format!(
            "{} is there already. To replace it, open Settings, Environment in ADE",
            names.join(", ")
        )),
        Ok(Err(Refusal::Unknown)) => bad("ADE cannot save this value"),
        Err(error) => {
            log(format_args!("cannot save a secret: {error:#}"));
            refuse(
                StatusCode::INTERNAL_SERVER_ERROR,
                "ADE cannot save this value",
            )
        }
    }
}

#[derive(Deserialize)]
struct RunCommand {
    folder: String,
    command: Vec<String>,
    /// Empty for all that the project can use.
    only: Vec<String>,
    environment: Environment,
}

async fn run_command(State(app): State<Arc<App>>, headers: HeaderMap, body: Body) -> Response {
    if let Err(refused) = check(&app, &headers) {
        return refused;
    }
    let request: RunCommand = match read_private(body).await {
        Ok(request) => request,
        Err(failure) => return failure.into_response(),
    };
    let (out, parts) = mpsc::channel(MAX_WAITING);
    // Tracked, so that the server waits for the command to end.
    let tasks = app.tasks.clone();
    tasks.spawn(async move {
        let last = match ask_and_run(&app, request, &out).await {
            Ok(code) => Part::End(code),
            Err(problem) => Part::NotRun(problem),
        };
        // A terminal that reads nothing must not hold up the end of the server.
        tokio::select! {
            _ = out.send(last) => {}
            () = app.stop.cancelled() => {}
        }
    });
    let parts = stream::unfold(parts, async |mut parts| {
        let part = parts.recv().await?;
        Some((Ok::<_, Infallible>(Bytes::from(part.into_bytes())), parts))
    });
    Body::from_stream(parts).into_response()
}

/// Gives the exit code. An error is for the terminal.
async fn ask_and_run(
    app: &App,
    request: RunCommand,
    out: &mpsc::Sender<Part>,
) -> Result<Option<i32>, String> {
    let (task, mut values) = read_task(app, request).await?;
    let is_allowed = {
        let asked = lock(&app.terminals.asked);
        let mut allowed = asked.allowed.iter();
        allowed.any(|allowed| allowed.task == task && allowed.stamps == values.stamps)
    };
    if !is_allowed {
        // First, because the next answer says something about the values. Without a limit, someone
        // could guess them.
        app.terminals.may_ask()?;
        // With and without the quotes, because they can stand in the middle of a value.
        let all = format!("{}\n{}", task.command.join(" "), line(&task.command));
        check_command(&app.agents, all).await?;
        let id = crate::random_id();
        let question = Question(&app.terminals, id.clone());
        let waiting = Waiting {
            id,
            at: now_ms(),
            command: shown(&task, &values),
            folder: visible_line(&task.folder.to_string_lossy()).into_owned(),
            project: visible_line(&project::name(&task.project)).into_owned(),
            environment: task.environment,
            names: task.names.clone(),
            cautions: values.cautions.clone(),
        };
        let answered = app.terminals.ask(waiting.clone())?;
        let note = format!(
            "ADE asks in the app whether this can run with {}",
            task.names.join(", ")
        );
        let _ = out.send(Part::Note(note)).await;
        let answer = tokio::select! {
            answer = answered => answer.unwrap_or(Answer::No),
            () = out.closed() => return Err("The terminal has gone".to_owned()),
            () = app.stop.cancelled() => return Err("ADE stops".to_owned()),
        };
        drop(question);
        if matches!(answer, Answer::No) {
            return Err("You did not allow this command in ADE".to_owned());
        }
        // They can have changed since. The user can have said yes only to what the card showed.
        values = values_for(app, &task).await?;
        if !values.cautions.are_in(&waiting.cautions) {
            return Err("The secrets changed while ADE asked. Run the command again".to_owned());
        }
        if matches!(answer, Answer::Again) {
            let mut asked = lock(&app.terminals.asked);
            asked.allowed.retain(|allowed| allowed.task != task);
            asked.allowed.push(Allowed {
                task: task.clone(),
                stamps: values.stamps.clone(),
                shown: waiting,
            });
            drop(asked);
            app.terminals.changed();
        }
    }
    start(app, task, values, out).await
}

async fn read_task(app: &App, request: RunCommand) -> Result<(Task, Values), String> {
    let RunCommand {
        folder,
        command,
        only: mut names,
        environment,
    } = request;
    if command.first().is_none_or(String::is_empty) {
        return Err("Write a command after --".to_owned());
    }
    if command.iter().any(|word| word.contains('\0')) {
        return Err("A command cannot contain a zero character".to_owned());
    }
    if command
        .iter()
        .map(|word| word.chars().count() + 1)
        .sum::<usize>()
        > MAX_COMMAND
    {
        return Err(format!(
            "The command is longer than {MAX_COMMAND} characters, which is too much to read. \
             Write it into a script"
        ));
    }
    let project = project_of(&folder)?;
    let folder = Path::new(&folder).canonicalize();
    let folder = folder.map_err(|error| format!("ADE cannot open this folder: {error}"))?;
    if names.is_empty() {
        let usable = usable(app, &project, environment).await?;
        let secrets = usable
            .into_iter()
            .filter(|(_, usable)| usable.kind == Kind::Secret);
        names = secrets.map(|(name, _)| name).collect();
    }
    names.sort_unstable();
    names.dedup();
    if names.is_empty() {
        return Err(format!(
            "{} has no secrets for {}. Add one with: ade secret set NAME",
            visible_line(&project::name(&project)),
            word_for(environment)
        ));
    }
    if names.len() > MAX_NAMES {
        return Err(format!(
            "A command can use {MAX_NAMES} secrets. Choose them with --only NAME"
        ));
    }
    let task = Task {
        command,
        folder,
        project,
        names,
        environment,
    };
    let values = values_for(app, &task).await?;
    Ok((task, values))
}

fn word_for(environment: Environment) -> &'static str {
    match environment {
        Environment::Development => "development",
        Environment::Staging => "staging",
    }
}

async fn usable(
    app: &App,
    project: &str,
    environment: Environment,
) -> Result<std::collections::BTreeMap<String, Usable>, String> {
    let variables = &app.agents.variables;
    let usable = variables.usable(Some(project.to_owned()), environment);
    usable.await.map_err(|error| {
        log(format_args!("cannot read variables: {error:#}"));
        NO_ANSWER.to_owned()
    })
}

/// The values that a command needs now.
async fn values_for(app: &App, task: &Task) -> Result<Values, String> {
    let usable = usable(app, &task.project, task.environment).await?;
    for name in &task.names {
        let name = visible_line(name);
        match usable.get(&*name) {
            Some(Usable {
                kind: Kind::Plain, ..
            }) => {
                return Err(format!(
                    "{name} is a plain variable, which each command has already"
                ));
            }
            Some(Usable { value: None, .. }) => {
                return Err(format!(
                    "ADE cannot open {name}. Give it a new value in Settings, Environment"
                ));
            }
            Some(_) => {}
            None => {
                return Err(format!(
                    "There is no secret {name} for {}",
                    word_for(task.environment)
                ));
            }
        }
    }
    let mut values = Values {
        plain: Vec::new(),
        secrets: Vec::new(),
        stamps: Vec::new(),
        cautions: Cautions::default(),
    };
    for (name, usable) in usable {
        let Some(value) = usable.value else { continue };
        let list = if usable.kind == Kind::Plain {
            &mut values.plain
        } else if task.names.contains(&name) {
            if usable.unseen {
                values.cautions.unseen.push(name.clone());
            }
            if !is_removed(&value) {
                values.cautions.short.push(name.clone());
            }
            &mut values.secrets
        } else {
            continue;
        };
        list.push((name.clone(), value));
        values.stamps.push((name, usable.stamp));
    }
    Ok(values)
}

/// The command as people see it: without the values, and with hidden characters made visible.
fn shown(task: &Task, values: &Values) -> String {
    let secrets = values.secrets.iter();
    let mut filter = Filter::new(secrets.map(|(name, value)| (name.as_str(), &**value)));
    visible_text(&filter.clean(&line(&task.command))).into_owned()
}

async fn start(
    app: &App,
    task: Task,
    values: Values,
    out: &mpsc::Sender<Part>,
) -> Result<Option<i32>, String> {
    let Ok(_running) = app.terminals.running.try_acquire() else {
        return Err(format!("{MAX_RUNNING} commands of terminals run already"));
    };
    let folder = files::open_inside(&task.folder, Path::new(""));
    let folder = folder.map_err(|error| format!("ADE cannot open this folder: {error}"))?;
    let in_use = app.agents.in_use.command(&task.folder);
    let in_use = in_use.ok_or("ADE is deleting this folder")?;
    let note = Use {
        at: now_ms(),
        session_id: String::new(),
        agent: String::new(),
        command: shown(&task, &values),
        names: task.names,
        exit_code: None,
    };
    let secrets = (values.stamps.iter())
        .filter(|(name, _)| values.secrets.iter().any(|(secret, _)| secret == name));
    let ids = secrets.filter_map(|(_, stamp)| match stamp {
        Stamp::Saved { id, .. } => Some(id.clone()),
        Stamp::Session(_) => None,
    });
    let variables = &app.agents.variables;
    let num = variables.used(note, ids.collect()).await.map_err(|error| {
        log(format_args!("cannot note a command: {error:#}"));
        "ADE cannot save that this command runs, so it did not start it"
    })?;
    let job = LiveJob {
        command: task.command,
        folder,
        path: task.folder,
        plain: values.plain,
        secrets: values.secrets,
        stop: app.stop.clone(),
        in_use,
    };
    let ended = run::live(job, out).await;
    let code = ended.as_ref().ok().copied().flatten();
    if let Err(error) = variables.use_ended(num, code).await {
        log(format_args!("cannot note the end of a command: {error:#}"));
    }
    ended
}

#[cfg(test)]
mod tests {
    use super::{line, quoted};

    #[test]
    fn a_command_should_be_shown_as_a_shell_reads_it() {
        assert_eq!(quoted("db:migrate"), "db:migrate");
        assert_eq!(quoted("two words"), "'two words'");
        assert_eq!(quoted("it's $HOME"), r"'it'\''s $HOME'");
        assert_eq!(quoted(""), "''");
        let command = ["A=./b", "C=d"].map(str::to_owned);
        assert_eq!(line(&command), "'A=./b' C=d");
    }
}
