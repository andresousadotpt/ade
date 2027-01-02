//! The side of the agent that asks: it finds the server and the project there, sends the code, and
//! follows a task until it has ended.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::time::{Instant, sleep, timeout};
use tokio_util::sync::CancellationToken;

use super::code::{self, MAX_LEFT, MAX_PACK, Snapshot, Work};
use super::helper::Did;
use super::look;
use super::{Links, MAX_PIECE, MAX_PROJECTS, Outcome, Progress, end_of};
use crate::App;
use crate::agents::{Agents, lock};
use crate::conversation::shown_id;
use crate::describe::{shorten, visible_line, visible_text};
use crate::exposed;

use crate::helpers::{self, WHOLE_TIME};
use crate::log;
use crate::mcp::LookCall;
use crate::model::{SentCode, Stage};
use crate::project;
use crate::shared::Target;
use crate::shared::link::Problem;
use crate::shared::right::Level;

/// One part of the code. A slow line must get it there in a few seconds.
const PIECE: usize = 1024 * 1024;
/// Without an answer for so long, nobody knows how the command ended.
const PATIENCE: Duration = Duration::from_secs(10 * 60);
/// Before anything runs there, it is not worth waiting long.
const SHORT: Duration = Duration::from_secs(30);
const PAUSE: Duration = Duration::from_secs(3);
/// How long to wait when an answer came at once and has nothing new.
const REST: Duration = Duration::from_secs(5);
/// Between two changes of an agent.
const BREATH: Duration = Duration::from_millis(250);
/// How long that server may take until the task begins.
const PREPARE_TIME: Duration = Duration::from_secs(10 * 60);
/// How long a command may run there. That server ends it after 30 minutes by itself.
const RUN_TIME: Duration = Duration::from_secs(35 * 60);
/// The same for an agent, which that server ends after 60 minutes.
const HELP_TIME: Duration = Duration::from_secs(65 * 60);
/// How often an agent can change between work and waiting. More is no news.
const MAX_CHANGES: usize = 500;
/// Of the name of a project or a system.
const MAX_NAME: usize = 100;
const MAX_PROBLEM: usize = 1_000;
const MAX_AGENTS: usize = 50;
/// How long somebody who stops a command waits for the other server to hear of it.
const STOP_TIME: Duration = Duration::from_secs(8);
/// When this server stops itself.
const LAST_TIME: Duration = Duration::from_secs(1);

/// Another server, and what it lets this one do.
#[derive(Deserialize)]
struct About {
    level: Level,
    system: String,
    projects: Vec<Project>,
}

#[derive(Deserialize)]
struct Project {
    id: String,
    name: String,
    roots: Vec<String>,
}

pub struct Job {
    pub agents: Arc<Agents>,
    pub links: Arc<Links>,
    pub session: String,
    pub target: Target,
    pub project: Option<String>,
    pub command: String,
    pub write: Option<String>,
    /// Inside the folder of the session.
    pub folder: String,
    /// The command is a task for this agent there.
    pub hands: Option<Hands>,
    pub stop: CancellationToken,
    /// What the task is called there. It is also in the chat here, so that ADE can still end it
    /// after a crash.
    pub id: String,
}

/// An agent of the other server, which gets a task.
pub struct Hands {
    pub agent: String,
    pub model: Option<String>,
    pub title: String,
    /// The session of a helper that goes on, and the last commit of it that is here.
    pub again: Option<(String, String)>,
}

impl Links {
    /// The server that the agent means. An error is for the agent.
    pub async fn target(&self, name: &str) -> Result<Target, String> {
        let all = self.shared.targets().await.map_err(|error| {
            log(format_args!("cannot read the links: {error:#}"));
            "ADE cannot read the links. Try again".to_owned()
        })?;
        let wanted = name.trim();
        let same = |target: &&Target| target.name == wanted || target.machine == wanted;
        let mut found = all.iter().filter(same);
        if found.next().is_some() && found.next().is_some() {
            return Err(format!("Two servers are called {wanted}. Use the id"));
        }
        let names: Vec<_> = all
            .iter()
            .map(|target| visible_line(&target.name))
            .collect();
        let names = names.join(", ");
        let found = all.iter().position(|target| same(&target));
        let mut all = all;
        match found {
            Some(position) => Ok(all.swap_remove(position)),
            None if all.is_empty() => Err("No link leads from this server to another one".into()),
            None => Err(format!(
                "There is no such server. These are linked: {names}"
            )),
        }
    }

    /// Asks until there is an answer, or for so long. An error is for the agent and the user.
    async fn ask<T: DeserializeOwned>(
        &self,
        target: &Target,
        ask: Value,
        patience: Duration,
    ) -> Result<T, String> {
        let until = Instant::now() + patience;
        let name = visible_line(&target.name);
        loop {
            let problem = match self.shared.ask_link(&target.machine, ask.clone()).await {
                Ok(Ok(answer)) => {
                    return serde_json::from_value(answer).map_err(|_| {
                        format!("ADE cannot read the answer of {name}. It may have another version")
                    });
                }
                Ok(Err(words)) => return Err(format!("{name}: {}", visible_line(&words))),
                Err(problem) => problem,
            };
            let may_pass = matches!(problem, Problem::Silent | Problem::Another | Problem::Stuck);
            if !may_pass || Instant::now() + PAUSE > until {
                return Err(format!("{name}: {}", problem.words()));
            }
            sleep(PAUSE).await;
        }
    }

    /// The agents that could work there for one of this server.
    pub async fn agents_at(&self, server: &str) -> Result<Vec<helpers::Shown>, String> {
        agents_of(self, &self.target(server).await?).await
    }

    async fn about_of(&self, target: &Target, patience: Duration) -> Result<About, String> {
        let mut about: About = self.ask(target, json!({ "about": {} }), patience).await?;
        // What the other server says about itself is only as good as that server.
        let is_id = |id: &str| id.len() == 16 && id.bytes().all(|b| b.is_ascii_hexdigit());
        about.projects.retain(|project| is_id(&project.id));
        about.projects.truncate(MAX_PROJECTS);
        let plain = |text: &str| shorten(visible_line(text).into_owned(), MAX_NAME);
        about.system = plain(&about.system);
        for project in &mut about.projects {
            project.name = plain(&project.name);
        }
        Ok(about)
    }
}

/// The first commits of the project of a session.
async fn roots_of(links: &Links, agents: &Agents, session: &str) -> (Option<String>, Vec<String>) {
    let Some(key) = agents.project_of(session) else {
        return (None, Vec::new());
    };
    let roots = links.roots(&key).await;
    (Some(project::name(&key)), roots)
}

/// The project there that is the same as the one here. With a name or an id, only this one.
fn same_project<'a>(
    there: &'a [Project],
    wanted: Option<&str>,
    (name, roots): &(Option<String>, Vec<String>),
    must_match: bool,
) -> Result<&'a Project, String> {
    let is_same = |one: &&Project| one.roots.iter().any(|root| roots.contains(root));
    if let Some(wanted) = wanted {
        let named = |one: &&Project| one.id == wanted || one.name == wanted;
        let mut found: Vec<_> = there.iter().filter(named).collect();
        if found.len() > 1 {
            found.retain(is_same);
        }
        return match found[..] {
            [] => Err("There is no project with this name that the link counts for".to_owned()),
            [one] if must_match && !is_same(&one) => Err(
                "This is not the project of this session: it has another first commit".to_owned(),
            ),
            [one] => Ok(one),
            _ => Err("Several projects there have this name. Use the id".to_owned()),
        };
    }
    let mut same: Vec<_> = there.iter().filter(is_same).collect();
    if same.len() > 1
        && let Some(name) = name
    {
        // Otherwise the one that was used last.
        same.sort_by_key(|one| one.name != *name);
    }
    same.first().copied().ok_or_else(|| {
        "The project of this session is not there, or the link does not count for it. ADE does \
         not copy a whole project. The user can clone it there and use it once"
            .to_owned()
    })
}

// ---- Looks ----

/// What `linked_servers` says.
pub async fn servers(app: &App, session: &str) -> Result<String, String> {
    let targets = app.shared.targets().await.map_err(|error| {
        log(format_args!("cannot read the links: {error:#}"));
        "ADE cannot read the links. Try again"
    })?;
    if targets.is_empty() {
        return Ok("No link leads from this server to another one".to_owned());
    }
    let own = roots_of(&app.links, &app.agents, session).await;
    let asked = targets
        .iter()
        .map(|target| app.links.about_of(target, Duration::ZERO));
    let answers = futures_util::future::join_all(asked).await;
    let mut text = String::new();
    for (target, answer) in targets.iter().zip(answers) {
        let name = visible_line(&target.name);
        let about = match answer {
            Ok(about) => about,
            // It begins with the name.
            Err(problem) => {
                text.push_str(&format!("- {problem}\n"));
                continue;
            }
        };
        let level = match about.level {
            Level::None => "nothing",
            Level::Read => "only read",
            Level::Ask => "read. Each command and each file needs a yes of the user there",
            Level::Edit => "read, and write files. Each command needs a yes of the user there",
            Level::Auto => {
                "read, and write files. Each new command needs a yes of the user there, and the \
                 same command again does not"
            }
            Level::Full => "read, write files and run commands",
        };
        text.push_str(&format!("- {name} ({}). You may {level}.\n", about.system));
        for project in &about.projects {
            let same = project.roots.iter().any(|root| own.1.contains(root));
            let same = if same { ", the same as here" } else { "" };
            text.push_str(&format!("  - {} (id {}{same})\n", project.name, project.id));
        }
        if about.projects.is_empty() {
            text.push_str("  - It has no project yet\n");
        }
    }
    Ok(text.trim_end().to_owned())
}

/// An agent there, and its model as its name and its value.
pub struct AgentThere {
    pub id: String,
    pub name: String,
    pub model: Option<(String, String)>,
}

/// The agent that a helper there should be. An error is for the agent that asks.
pub async fn agent_there(
    links: &Links,
    server: &str,
    agent: &str,
    model: Option<&str>,
) -> Result<AgentThere, String> {
    let agent = agent.trim();
    let target = links.target(server).await?;
    let all = agents_of(links, &target).await?;
    let agent = all
        .iter()
        .find(|one| one.id == agent)
        .or_else(|| all.iter().find(|one| one.name == agent))
        .ok_or("There is no such agent. Call list_agents with the server")?;
    let model = match model.map(str::trim) {
        None => None,
        Some(wanted) => {
            let models = || agent.models.iter();
            let found = models().find(|(value, _)| value == wanted);
            let found = found.or_else(|| models().find(|(_, name)| name == wanted));
            let (value, name) = found.ok_or_else(|| {
                format!(
                    "{} does not offer this model there. Call list_agents with the server",
                    agent.name
                )
            })?;
            Some((name.clone(), value.clone()))
        }
    };
    Ok(AgentThere {
        id: agent.id.clone(),
        name: agent.name.clone(),
        model,
    })
}

/// What `list_agents` says about another server.
pub async fn agents(links: &Links, server: &str) -> Result<String, String> {
    let target = links.target(server).await?;
    let all = agents_of(links, &target).await?;
    let name = visible_line(&target.name);
    Ok(format!("On {name}:\n{}", helpers::words(&all, None)))
}

async fn agents_of(links: &Links, target: &Target) -> Result<Vec<helpers::Shown>, String> {
    #[derive(Deserialize)]
    struct There {
        agents: Vec<helpers::Shown>,
    }
    let ask = json!({ "agents": {} });
    let mut there: There = links.ask(target, ask, Duration::ZERO).await?;
    there.agents.truncate(MAX_AGENTS);
    let short = |text: &mut String| *text = shorten(visible_line(text).into_owned(), MAX_NAME);
    for agent in &mut there.agents {
        agent.models.truncate(MAX_AGENTS);
        short(&mut agent.id);
        short(&mut agent.name);
        for (value, name) in &mut agent.models {
            short(value);
            short(name);
        }
    }
    Ok(there.agents)
}

pub async fn look(app: &App, session: &str, call: LookCall) -> Result<String, String> {
    #[derive(Deserialize)]
    struct Text {
        text: String,
    }
    let links = &app.links;
    // Nobody is asked about a look. Such a text could make the agent carry something from there.
    if app.agents.session(session).is_none_or(|s| s.guarded) {
        return Err(
            "This session has text that other people wrote, so its agent may not look at another \
             server. Use run_on_server, which the user can allow"
                .to_owned(),
        );
    }
    let target = links.target(&call.server).await?;
    let about = links.about_of(&target, Duration::ZERO).await?;
    let own = roots_of(links, &app.agents, session).await;
    let project = same_project(&about.projects, call.project.as_deref(), &own, false)?;
    let look = json!({
        "project": project.id,
        "session": call.session,
        "path": call.path,
        "list": call.list,
    });
    // The end of a chat says how the work stands.
    let cut = match &call.session {
        Some(_) => look::end_of,
        None => look::start_of,
    };
    let found: Text = links
        .ask(&target, json!({ "look": look }), Duration::ZERO)
        .await?;
    Ok(format!(
        "From {} on {}:\n\n{}",
        project.name,
        visible_line(&target.name),
        cut(&visible_text(&found.text))
    ))
}

// ---- Tasks ----

/// Does everything until the task has ended. `news` hears how it goes.
pub async fn run(job: Job, news: impl Fn(Stage, Option<String>, Option<Box<SentCode>>)) -> Outcome {
    let id = &job.id;
    let mut started = false;
    let done = tokio::select! {
        biased;
        () = job.stop.cancelled() => None,
        done = go(&job, id, &mut started, &news) => Some(done),
    };
    match done {
        Some(Ok(outcome)) => outcome,
        Some(Err(problem)) => Outcome {
            problem: Some(problem),
            ..Outcome::default()
        },
        None => Outcome {
            stopped: true,
            problem: match started {
                true => stop(&job, id).await,
                false => None,
            },
            ..Outcome::default()
        },
    }
}

/// Ends the task there. Gives a problem when the other server may not know of it.
async fn stop(job: &Job, id: &str) -> Option<String> {
    let ask = json!({ "stop": { "task": id } });
    let leaves = job.agents.stop.is_cancelled();
    let time = if leaves { LAST_TIME } else { STOP_TIME };
    let asked = job
        .links
        .ask::<Value>(&job.target, ask.clone(), Duration::ZERO);
    if let Ok(Ok(_)) = timeout(time, asked).await {
        return None;
    }
    if !leaves {
        let (links, target) = (Arc::clone(&job.links), job.target.clone());
        let stop = job.agents.stop.clone();
        job.agents.tasks.spawn(async move {
            tokio::select! {
                () = stop.cancelled() => {}
                _ = links.ask::<Value>(&target, ask, PATIENCE) => {}
            }
        });
    }
    Some(format!(
        "{} did not hear of the stop yet, so the command may still run there",
        visible_line(&job.target.name)
    ))
}

/// Ends the tasks that were open when this server went away in the middle: here, they are over.
pub fn stop_lost(links: &Arc<Links>, agents: &Agents, lost: Vec<(String, String)>) {
    for (machine, row_id) in lost {
        let (links, stop) = (Arc::clone(links), agents.stop.clone());
        let ask = json!({ "stop": { "task": shown_id(&row_id) } });
        agents.tasks.spawn(async move {
            // Without a link, nothing of it works there any more.
            let Ok(target) = links.target(&machine).await else {
                return;
            };
            tokio::select! {
                () = stop.cancelled() => {}
                _ = links.ask::<Value>(&target, ask, PATIENCE) => {}
            }
        });
    }
}

async fn go(
    job: &Job,
    id: &str,
    started: &mut bool,
    news: &impl Fn(Stage, Option<String>, Option<Box<SentCode>>),
) -> Result<Outcome, String> {
    #[derive(Deserialize)]
    struct Have {
        have: Vec<String>,
    }
    #[derive(Deserialize)]
    struct State {
        number: u64,
        progress: Progress,
    }
    let Job {
        agents,
        links,
        target,
        ..
    } = job;
    let about = links.about_of(target, SHORT).await?;
    let own = roots_of(links, agents, &job.session).await;
    let project = same_project(&about.projects, job.project.as_deref(), &own, true)?;
    let name = visible_line(&target.name).into_owned();
    if about.level < Level::Ask {
        return Err(format!("{name} allows only reading over this link"));
    }

    let session = agents.session(&job.session);
    let session = session.ok_or("This session is gone")?;
    let folder = session.folder.ok_or("This session has no folder")?;
    let folder = Path::new(&folder);
    let again = job.hands.as_ref().and_then(|hands| hands.again.as_ref());
    let Snapshot { code, inside, .. } = match again {
        // It works with what it has already.
        Some((_, commit)) => Snapshot {
            code: SentCode {
                commit: commit.clone(),
                uncommitted: 0,
                left_out: Vec::new(),
                more: 0,
            },
            inside: PathBuf::new(),
            root: PathBuf::new(),
            left: Vec::new(),
            unnamed: std::collections::BTreeSet::new(),
        },
        None => {
            let search = |root, paths| exposed::with_values(agents, root, paths);
            let snapshot = code::snapshot(folder, search, &links.free_file()).await?;
            news(Stage::Sends, None, Some(Box::new(snapshot.code.clone())));
            snapshot
        }
    };

    let upload = if again.is_some() {
        None
    } else {
        let commits = code::candidates(folder, &code.commit).await?;
        let ask = json!({ "have": { "project": project.id, "commits": commits } });
        let Have { have } = links.ask(target, ask, SHORT).await?;
        match have.contains(&code.commit) {
            true => None,
            false => Some(send(job, folder, &code.commit, &have).await?),
        }
    };
    let in_project = |path: &str| inside.join(path).to_string_lossy().into_owned();
    let titles = exposed::without_values(agents, vec![session.title]).await;
    let title = titles.ok().and_then(|mut titles| titles.pop().flatten());
    let title = title.unwrap_or_else(|| "A session".to_owned());
    let start = json!({
        "task": id,
        "project": project.id,
        "from": { "session": job.session, "title": title, "guarded": session.guarded },
        "code": code,
        "upload": upload,
        "command": job.command,
        "write": job.write.as_deref().map(in_project),
        "folder": in_project(&job.folder).trim_end_matches('/'),
        "agent": job.hands.as_ref().map(|hands| json!({
            "id": hands.agent,
            "model": hands.model,
            "title": hands.title,
            "helper": hands.again.as_ref().map(|(session, _)| session),
        })),
    });
    *started = true;
    links
        .ask::<Value>(target, json!({ "start": start }), SHORT)
        .await?;
    news(Stage::Prepares, None, None);

    let (mut seen, mut stage) = (0, Stage::Prepares);
    let mut runs_since: Option<Instant> = None;
    // An agent works and waits in turns.
    let (mut ran, mut changes) = (Duration::ZERO, 0);
    let helps = job.hands.is_some();
    let most = if helps { HELP_TIME } else { RUN_TIME };
    let began = Instant::now();
    loop {
        if stage == Stage::Prepares && began.elapsed() > PREPARE_TIME {
            return Err(format!(
                "{name} took more than 10 minutes to begin, so ADE gave up"
            ));
        }
        if began.elapsed() > WHOLE_TIME + PATIENCE {
            return Err(format!(
                "It did not end in 24 hours on {name}, so ADE gave up"
            ));
        }
        let runs = runs_since.map_or(Duration::ZERO, |since| since.elapsed());
        if ran + runs > most {
            return Err(format!(
                "Could not check how it ended. {name} does not say that it did"
            ));
        }
        let ask = json!({ "wait": { "task": id, "seen": seen } });
        let (asked, before) = (Instant::now(), stage);
        let state = links.ask::<State>(target, ask, PATIENCE).await;
        let State { number, progress } =
            state.map_err(|problem| format!("Could not check how it ended. {problem}"))?;
        seen = number;
        // It only goes forward, so that no answer is worth a second note.
        match progress {
            Progress::Prepares => {}
            Progress::Waits { session }
                if helps
                    && stage == Stage::Runs
                    && changes < MAX_CHANGES
                    && is_session(&session) =>
            {
                (stage, changes) = (Stage::Waits, changes + 1);
                ran += runs_since
                    .take()
                    .map_or(Duration::ZERO, |since| since.elapsed());
                news(stage, Some(session), None);
            }
            Progress::Waits { session } if stage == Stage::Prepares && is_session(&session) => {
                stage = Stage::Waits;
                news(stage, Some(session), None);
            }
            Progress::Runs { session } if stage != Stage::Runs && is_session(&session) => {
                stage = Stage::Runs;
                runs_since = Some(Instant::now());
                news(stage, Some(session), None);
            }
            Progress::Waits { session } | Progress::Runs { session } if is_session(&session) => {}
            Progress::Waits { .. } | Progress::Runs { .. } => {
                return Err(format!(
                    "ADE cannot read the answer of {name}. It may have another version"
                ));
            }
            Progress::Ended(mut outcome) => {
                outcome.session = outcome.session.filter(|session| is_session(session));
                outcome.output = end_of(visible_output(&outcome.output));
                if outcome.problem.is_none() && outcome.stopped {
                    outcome.problem = Some(format!("It was stopped on {name}"));
                }
                if let Some(problem) = &mut outcome.problem {
                    let words = shorten(visible_line(problem).into_owned(), MAX_PROBLEM);
                    *problem = format!("{name}: {words}");
                }
                if let Some(session) = outcome.session.clone()
                    && stage != Stage::Runs
                {
                    news(Stage::Runs, Some(session), None);
                }
                outcome.helper = match outcome.helper.take() {
                    Some(did) if helps => {
                        let done = fetch(job, id, folder, &code.commit, did).await;
                        done.unwrap_or_else(|problem| {
                            // The answer is worth something without it.
                            outcome.output.push_str(&format!(
                                "\n\n[ADE has no work of this helper: {problem}]"
                            ));
                            None
                        })
                    }
                    _ => None,
                };
                return Ok(*outcome);
            }
        }
        // A server that works as it should waits with such an answer.
        if stage == before && asked.elapsed() < Duration::from_secs(1) {
            sleep(REST).await;
        } else if helps {
            // It can change often.
            sleep(BREATH).await;
        }
    }
}

/// Gets what a helper did there, and looks at it. Nothing of what the other server says about it
/// counts, but the names of what stayed there.
async fn fetch(
    job: &Job,
    id: &str,
    folder: &Path,
    sent: &str,
    did: Did,
) -> Result<Option<Did>, String> {
    #[derive(Deserialize)]
    struct Piece {
        data: String,
        size: usize,
    }
    const UNREADABLE: &str = "ADE cannot read what the other server sent";
    let begins = did.begins.unwrap_or_else(|| sent.to_owned());
    let Some(there) = did.work else {
        return Ok(Some(Did {
            begins: Some(begins),
            work: None,
        }));
    };
    let goes_on = job
        .hands
        .as_ref()
        .is_some_and(|hands| hands.again.is_some());
    if !code::is_commit(&there.commit)
        || !code::is_commit(&begins)
        || (!goes_on && begins != sent)
        || there.left_out.len() > MAX_LEFT
    {
        return Err(UNREADABLE.to_owned());
    }
    let mut work = Work {
        commit: begins.clone(),
        ..Work::default()
    };
    if there.commit != begins {
        // Only the last one that was asked for is kept there.
        let one = {
            let mut all = lock(&job.links.fetches);
            Arc::clone(all.entry(job.target.machine.clone()).or_default())
        };
        let _one = one.lock().await;
        let mut pack = Vec::new();
        loop {
            let ask = json!({ "work": { "task": id, "at": pack.len() } });
            let Piece { data, size } = job.links.ask(&job.target, ask, SHORT).await?;
            let data = BASE64_STANDARD.decode(data).map_err(|_| UNREADABLE)?;
            let end = pack.len() + data.len();
            // Small pieces would take forever.
            let is_small = data.len() < MAX_PIECE / 2 && end < size;
            if data.is_empty() || size > MAX_PACK || end > size || is_small {
                return Err(UNREADABLE.to_owned());
            }
            pack.extend(data);
            if pack.len() == size {
                break;
            }
        }
        code::take(folder, Some(pack), &there.commit, Some(&begins)).await?;
        work = code::check_work(folder, &begins, &there.commit).await?;
    }
    let left = there.left_out.iter().map(|name| code::left_name(name));
    (work.left_out, work.more) = (left.collect(), there.more);
    Ok(Some(Did {
        work: helpers::note(&begins, work),
        begins: Some(begins),
    }))
}

fn without_colours(text: &str) -> String {
    let mut parts = text.split("\x1b[");
    let mut plain = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let end = part.find(|c: char| ('@'..='~').contains(&c));
        plain.push_str(end.map_or("", |end| &part[end + 1..]));
    }
    plain
}

/// The output of another server, for an agent. The colours of a terminal say nothing to it.
fn visible_output(output: &str) -> String {
    let plain = without_colours(output)
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    visible_text(&plain).into_owned()
}

/// The id of a session, as ADE makes them.
fn is_session(id: &str) -> bool {
    id.len() <= 64 && id.starts_with("live-") && id[5..].bytes().all(|b| b.is_ascii_hexdigit())
}

/// Sends everything that is missing there. Gives the name of the upload.
async fn send(job: &Job, folder: &Path, commit: &str, have: &[String]) -> Result<String, String> {
    let pack = code::pack(folder, commit, have).await?;
    let upload = crate::random_id();
    for (number, piece) in pack.chunks(PIECE).enumerate() {
        let ask = json!({ "piece": {
            "upload": upload,
            "at": number * PIECE,
            "data": BASE64_STANDARD.encode(piece),
        } });
        job.links.ask::<Value>(&job.target, ask, SHORT).await?;
    }
    Ok(upload)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_should_have_no_colours_and_nothing_hidden() {
        let output = "\x1b[1;32mok\x1b[0m 1\r\nhalf\rwhole \u{202e}x\x07";
        assert_eq!(
            visible_output(output),
            "ok 1\nhalf\nwhole <U+202E>x<U+0007>"
        );
    }

    #[test]
    fn the_same_project_should_be_found_by_its_first_commit() {
        let project = |id: &str, name: &str, root: &str| Project {
            id: id.to_owned(),
            name: name.to_owned(),
            roots: vec![root.to_owned()],
        };
        let there = [
            project("1", "storefront", "b"),
            project("2", "api-old", "a"),
            project("3", "acme-api", "a"),
        ];
        let own = (Some("acme-api".to_owned()), vec!["a".to_owned()]);
        let find = |wanted, own, must| same_project(&there, wanted, own, must).map(|p| &*p.id);
        assert_eq!(find(None, &own, true), Ok("3"));
        assert_eq!(find(Some("2"), &own, true), Ok("2"));
        assert_eq!(find(Some("storefront"), &own, false), Ok("1"));
        // Another project can be read, but no code of this one goes there.
        assert!(find(Some("storefront"), &own, true).is_err());
        assert!(find(None, &(None, Vec::new()), true).is_err());
    }
}
