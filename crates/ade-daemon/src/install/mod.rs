//! Puts this server on another computer, over the user's own `ssh`. `docs/install.md` is the
//! contract.
//!
//! Each step is one command of `ssh`, and the app shows it. The script does the work there, so that
//! the user can also run it by hand.

mod http;
mod ssh;
mod tailnet;

use std::collections::VecDeque;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use self::ssh::{Input, Ran, Said, Ssh, Target};
use crate::agents::lock;
use crate::http::Failure;
use crate::shared::Shared;
use crate::shared::over_ssh::{Card, proven};
pub use http::routes;

const SCRIPT: &str = include_str!("install.sh");
/// Where everything is on the other computer. `ssh` starts in the home folder.
const FOLDER: &str = ".local/share/ade";
/// Finished and forgotten ones make room first.
const MAX_JOBS: usize = 8;
/// So much of what a step prints is shown, the last of it.
const MAX_SHOWN: usize = 16 * 1024;
const KINDS: [&str; 4] = ["linux-x64", "linux-arm64", "macos-x64", "macos-arm64"];
const TRY_AGAIN: Duration = Duration::from_secs(2);

/// What the app shows. The names are those of the contract.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Install {
    id: String,
    host: String,
    state: Phase,
    found: Option<Found>,
    steps: Vec<Step>,
    problem: Option<String>,
    machine: Option<String>,
    address: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Phase {
    Looking,
    Looked,
    Working,
    Reaching,
    Done,
    Failed,
}

#[derive(Clone, Serialize)]
struct Step {
    title: &'static str,
    command: String,
    state: StepState,
    output: String,
}

#[derive(Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum StepState {
    Runs,
    Done,
    Failed,
}

/// What is on the other computer.
#[derive(Clone, Default, PartialEq, Debug, Serialize)]
struct Found {
    system: String,
    /// In bytes.
    free: u64,
    git: Option<String>,
    version: Option<String>,
    tailnet: Option<String>,
    /// Of the program that fits. None when this app has none.
    size: Option<u64>,
    problem: Option<String>,
    #[serde(skip)]
    kind: String,
    /// The machine that is installed there.
    #[serde(skip)]
    id: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Task {
    Install,
    Update,
    Remove,
}

struct Job {
    shown: Mutex<Install>,
    ssh: Ssh,
    /// A server of the group that this is about.
    machine: Option<String>,
    cancel: CancellationToken,
}

/// Says why it goes no further, for the user.
type Done<T> = Result<T, String>;

pub struct Installs {
    jobs: Mutex<VecDeque<Arc<Job>>>,
    shared: Arc<Shared>,
    /// Programs for other systems.
    programs: Option<PathBuf>,
    tasks: TaskTracker,
    stop: CancellationToken,
}

impl Installs {
    pub fn new(
        shared: &Arc<Shared>,
        programs: Option<PathBuf>,
        tasks: TaskTracker,
        stop: CancellationToken,
    ) -> Arc<Self> {
        let all = Arc::new(Self {
            jobs: Mutex::default(),
            shared: Arc::clone(shared),
            programs,
            tasks,
            stop,
        });
        let last = Arc::clone(&all);
        all.tasks.spawn(async move {
            last.stop.cancelled().await;
            // Each one has a folder, and maybe a connection.
            lock(&last.jobs).clear();
        });
        all
    }

    fn job(&self, id: &str) -> Result<Arc<Job>, Failure> {
        let jobs = lock(&self.jobs);
        let job = jobs.iter().find(|job| lock(&job.shown).id == id);
        let gone = || Failure(StatusCode::NOT_FOUND, "this was closed already".to_owned());
        job.cloned().ok_or_else(gone)
    }

    /// Connects, and looks at the other computer. It changes nothing there.
    async fn look(
        self: &Arc<Self>,
        host: &str,
        machine: Option<String>,
    ) -> Result<Install, Failure> {
        let bad = |problem| Failure(StatusCode::BAD_REQUEST, problem);
        let target = Target::parse(host).map_err(bad)?;
        if let Some(machine) = &machine
            && self.shared.name_of(machine).await?.is_none()
        {
            return Err(bad("This server is not in the group any more".to_owned()));
        }
        let shown = Install {
            id: crate::random_id(),
            host: host.trim().to_owned(),
            state: Phase::Looking,
            found: None,
            steps: Vec::new(),
            problem: None,
            machine: machine.clone(),
            address: None,
        };
        let job = Arc::new(Job {
            shown: Mutex::new(shown.clone()),
            ssh: Ssh::new(target)?,
            machine,
            cancel: self.stop.child_token(),
        });
        {
            let mut jobs = lock(&self.jobs);
            if jobs.len() >= MAX_JOBS {
                let idle = jobs.iter().position(|job| !job.is_busy());
                let Some(old) = idle.and_then(|at| jobs.remove(at)) else {
                    let full = "Too many installations run already".to_owned();
                    return Err(Failure(StatusCode::CONFLICT, full));
                };
                old.cancel.cancel();
            }
            jobs.push_back(Arc::clone(&job));
        }
        let all = Arc::clone(self);
        self.spawn(&job, |job| async move {
            let found = all.find_out(&job).await?;
            let mut shown = lock(&job.shown);
            shown.found = Some(found);
            shown.state = Phase::Looked;
            Ok(())
        });
        Ok(shown)
    }

    /// Runs it until it ends or the user closes it.
    fn spawn<F>(&self, job: &Arc<Job>, work: impl FnOnce(Arc<Job>) -> F)
    where
        F: Future<Output = Done<()>> + Send + 'static,
    {
        let work = work(Arc::clone(job));
        let job = Arc::clone(job);
        self.tasks.spawn(async move {
            let ended = tokio::select! {
                () = job.cancel.cancelled() => return,
                ended = work => ended,
            };
            if let Err(problem) = ended {
                job.ssh.end().await;
                let mut shown = lock(&job.shown);
                shown.state = Phase::Failed;
                shown.problem = Some(problem);
            }
        });
    }

    async fn find_out(&self, job: &Job) -> Done<Found> {
        // A server there signs this, so that no other one can take its place.
        let question = crate::random_hex::<16>().map_err(own_problem)?;
        let look = format!("sh -s look {question}");
        let ran = job.step("Look", &look, Input::Text(SCRIPT.into())).await?;
        let mut found = Found::read(&ran.output, &question)?;
        if found.problem.is_none() {
            found.size = self.program(&found.kind).map(|(_, size)| size);
        }
        Ok(found)
    }

    /// The program for a system, and its size.
    fn program(&self, kind: &str) -> Option<(PathBuf, u64)> {
        // The other computer says it, and it gets into a path.
        if !KINDS.contains(&kind) {
            return None;
        }
        let other = self.programs.as_ref();
        let other = other.map(|folder| folder.join(format!("ade-daemon-{kind}")));
        let own = || (kind == own_kind()).then(crate::own_program::file)?.ok();
        let path = other.filter(|path| path.is_file()).or_else(own)?;
        let size = path.metadata().ok()?.len();
        Some((path, size))
    }

    /// Does what the user said yes to.
    fn go(
        self: &Arc<Self>,
        job: &Arc<Job>,
        task: Task,
        name: &str,
        address: &str,
    ) -> Result<(), Failure> {
        let wrong = |problem: &str| Failure(StatusCode::CONFLICT, problem.to_owned());
        if task == Task::Install {
            crate::shared::check_card(name, &[address.to_owned()])
                .map_err(|problem| Failure(StatusCode::BAD_REQUEST, problem))?;
        } else if job.machine.is_none() {
            return Err(wrong("This is not about a server of the group"));
        }
        let found = {
            let mut shown = lock(&job.shown);
            if shown.state != Phase::Looked {
                return Err(wrong("This is not ready yet, or it has run already"));
            }
            let found = shown.found.clone().unwrap_or_default();
            if let Some(problem) = &found.problem {
                return Err(wrong(problem));
            }
            if job.machine.is_some() && found.id != job.machine {
                return Err(wrong(
                    "Another server is on this computer. Check where ssh leads",
                ));
            }
            shown.state = Phase::Working;
            shown.address = (task == Task::Install).then(|| address.to_owned());
            found
        };
        let (all, name, address) = (Arc::clone(self), name.to_owned(), address.to_owned());
        self.spawn(job, |job| async move {
            match task {
                Task::Remove => all.remove(&job).await,
                Task::Install => {
                    let new = Some((name.as_str(), address.as_str()));
                    all.install(&job, &found.kind, new).await
                }
                Task::Update => all.install(&job, &found.kind, None).await,
            }
        });
        Ok(())
    }

    /// `new`: the name and the address of a server that is not in the group yet.
    async fn install(&self, job: &Job, kind: &str, new: Option<(&str, &str)>) -> Done<()> {
        let none = || "This app has no server program for that system".to_owned();
        let (program, _) = self.program(kind).ok_or_else(none)?;
        let cannot = |error: anyhow::Error| {
            crate::log(format_args!("cannot read the server program: {error:#}"));
            "This computer can't read its own server program".to_owned()
        };
        let sum = sum_of(&program).await.map_err(cannot)?;
        let to = |file: &str| {
            format!("umask 077; mkdir -p {FOLDER} && chmod 700 {FOLDER} && cat > {FOLDER}/{file}")
        };
        job.step(
            "Send the script",
            &to("install.sh"),
            Input::Text(SCRIPT.into()),
        )
        .await?;
        job.step("Send the server", &to("new"), Input::File(program))
            .await?;
        let script = format!("sh {FOLDER}/install.sh");
        job.step("Install", &format!("{script} install {sum}"), Input::none())
            .await?;
        let machine = match new {
            Some((name, address)) => self.join(job, name, address).await?,
            None => job.machine.clone().ok_or("It is not in the group")?,
        };
        job.step("Start", &format!("{script} start"), Input::none())
            .await?;
        job.ssh.end().await;
        let host = lock(&job.shown).host.clone();
        let kept = self.shared.keep_host(&machine, &host);
        kept.await.map_err(own_problem)?;
        {
            let mut shown = lock(&job.shown);
            shown.machine = Some(machine.clone());
            shown.state = Phase::Reaching;
        }
        // The rest goes without ssh. Something has to carry the port, and that can take the user.
        loop {
            let problem = self.shared.reaches(&machine).await.map_err(own_problem)?;
            {
                let mut shown = lock(&job.shown);
                shown.problem = problem.map(str::to_owned);
                if problem.is_none() {
                    shown.state = Phase::Done;
                }
            }
            if problem.is_none() {
                return Ok(());
            }
            tokio::time::sleep(TRY_AGAIN).await;
        }
    }

    /// Both take the other one into their group. Gives the id of the new one.
    async fn join(&self, job: &Job, name: &str, address: &str) -> Done<String> {
        let data = format!("--data {FOLDER}/data");
        // It signs this, so that it can't give the id of another computer.
        let question = crate::random_hex::<16>().map_err(own_problem)?;
        let ask = format!("{FOLDER}/bin/ade-daemon join-card {data} --question {question}");
        let ran = job.step("Ask for its key", &ask, Input::none()).await?;
        let mut card = read_card(&ran, &question)?;
        if self.shared.has_removed(&card).await.map_err(own_problem)? {
            // It was removed here, and didn't hear of it. A removed key can't come back.
            let fresh = format!("{ask} --leave");
            let ran = job.step("Make a new key", &fresh, Input::none()).await?;
            card = read_card(&ran, &question)?;
        }
        let welcome = self.shared.welcome(&card, name, address).await;
        let welcome = welcome.map_err(|Failure(_, problem)| problem)?;
        if let Some(welcome) = welcome {
            let text = serde_json::to_vec(&welcome).map_err(|error| error.to_string())?;
            let join = format!("{FOLDER}/bin/ade-daemon join-group {data}");
            job.step("Give it the shared settings", &join, Input::Text(text))
                .await?;
        }
        Ok(card.id)
    }

    /// Deletes everything there, and then takes it out of the group.
    async fn remove(&self, job: &Job) -> Done<()> {
        let machine = job.machine.clone().ok_or("It is not in the group")?;
        // Not the copy that is there: it deletes itself.
        job.step("Uninstall", "sh -s remove", Input::Text(SCRIPT.into()))
            .await?;
        job.ssh.end().await;
        let removed = self.shared.remove(&machine).await;
        removed.map_err(|Failure(_, problem)| {
            format!("ADE is not on that computer any more, but it is still in the group: {problem}")
        })?;
        lock(&job.shown).state = Phase::Done;
        Ok(())
    }

    fn close(&self, id: &str) -> Result<(), Failure> {
        let job = self.job(id)?;
        job.cancel.cancel();
        lock(&self.jobs).retain(|one| !Arc::ptr_eq(one, &job));
        Ok(())
    }
}

impl Job {
    fn is_busy(&self) -> bool {
        matches!(
            lock(&self.shown).state,
            Phase::Looking | Phase::Working | Phase::Reaching
        )
    }

    /// Runs one command there. An error is what the user should read.
    async fn step(self: &Job, title: &'static str, command: &str, input: Input) -> Done<Ran> {
        let at = {
            let mut shown = lock(&self.shown);
            shown.steps.push(Step {
                title,
                command: self.ssh.command(command),
                state: StepState::Runs,
                output: String::new(),
            });
            shown.steps.len() - 1
        };
        let output = Mutex::new(Vec::new());
        let show = |part: &[u8]| {
            let mut output = lock(&output);
            output.extend_from_slice(part);
            let more = output.len().saturating_sub(MAX_SHOWN);
            output.drain(..more);
            lock(&self.shown).steps[at].output = String::from_utf8_lossy(&output).into_owned();
        };
        let said: Said<'_> = &show;
        let ran = self.ssh.run(command, input, said).await;
        let problem = match &ran {
            Ok(ran) => ran.problem(),
            Err(error) => Some(format!("{error:#}")),
        };
        let mut shown = lock(&self.shown);
        let step = &mut shown.steps[at];
        step.state = match problem {
            Some(_) => StepState::Failed,
            None => StepState::Done,
        };
        match (problem, ran) {
            (None, Ok(ran)) => Ok(ran),
            (problem, _) => Err(problem.unwrap_or_default()),
        }
    }
}

impl Found {
    /// Reads what `look` of the script prints. A sign-in can print something before it.
    fn read(text: &str, question: &str) -> Done<Self> {
        let (_, text) = text
            .split_once("ade-look=1\n")
            .ok_or("The other computer said nothing that ADE can read")?;
        let of = |name: &str| {
            let mut lines = text.lines();
            let value = lines.find_map(|line| line.strip_prefix(name)?.strip_prefix('='));
            value.map(str::trim).filter(|value| !value.is_empty())
        };
        let (os, chip) = (of("os").unwrap_or("other"), of("chip").unwrap_or("?"));
        let problem = match (os, of("problem")) {
            ("linux" | "macos", Some("root")) => Some(
                "ssh signs in as root there, and ADE's server never runs as root. Make a user for \
                 it, and sign in as that one",
            ),
            ("linux", Some("systemd")) => Some(
                "This Linux has no systemd for its users, so nothing would keep the server running",
            ),
            ("linux" | "macos", _) => None,
            _ => Some("ADE's server runs on Linux and macOS"),
        };
        Ok(Self {
            system: format!("{}, {chip}", of("system").unwrap_or(os)),
            free: of("free")
                .and_then(|free| free.parse::<u64>().ok())
                .unwrap_or(0)
                .saturating_mul(1024),
            git: of("git").map(str::to_owned),
            version: of("version").map(str::to_owned),
            tailnet: of("tailnet").map(|name| name.trim_end_matches('.').to_owned()),
            size: None,
            problem: problem.map(str::to_owned),
            kind: format!("{os}-{chip}"),
            id: of("proof").and_then(|proof| proven(proof, question)),
        })
    }
}

fn own_kind() -> String {
    let chip = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        other => other,
    };
    format!("{}-{chip}", std::env::consts::OS)
}

/// The card is the last line. A sign-in can print something before it.
fn read_card(ran: &Ran, question: &str) -> Done<Card> {
    let last = ran.output.lines().rfind(|line| !line.trim().is_empty());
    let card = last.and_then(|line| Card::read(line, question));
    card.ok_or_else(|| "The new server said nothing that ADE can read".to_owned())
}

fn own_problem(error: anyhow::Error) -> String {
    crate::log(format_args!("an installation failed: {error:#}"));
    "This computer could not save it".to_owned()
}

async fn sum_of(path: &Path) -> Result<String> {
    let path = path.to_owned();
    let sum = tokio::task::spawn_blocking(move || -> std::io::Result<String> {
        let (mut file, mut sum) = (std::fs::File::open(path)?, Sha256::new());
        let mut part = vec![0; 64 * 1024];
        loop {
            match file.read(&mut part)? {
                0 => return Ok(crate::hex(&sum.finalize())),
                count => sum.update(&part[..count]),
            }
        }
    });
    sum.await?.context("cannot read it")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_look_should_be_read_after_what_a_sign_in_prints() {
        let read = |text| Found::read(text, "");
        let text = "Welcome!\nos=plan9\nade-look=1\nos=linux\nchip=arm64\nsystem=Ubuntu 24.04\nfree=2048\ngit=2.43.0\nversion=\ntailnet=hetzner-1.example.ts.net.\n";
        let found = read(text).unwrap();
        let wanted = Found {
            system: "Ubuntu 24.04, arm64".to_owned(),
            free: 2 * 1024 * 1024,
            git: Some("2.43.0".to_owned()),
            tailnet: Some("hetzner-1.example.ts.net".to_owned()),
            kind: "linux-arm64".to_owned(),
            ..Found::default()
        };
        assert_eq!(found, wanted);
        assert!(read("Welcome!").is_err());
        let other = read("ade-look=1\nos=other\n").unwrap();
        assert!(other.problem.unwrap().contains("Linux and macOS"));
        let old = read("ade-look=1\nos=linux\nproblem=systemd\n").unwrap();
        assert!(old.problem.unwrap().contains("systemd"));
        let root = read("ade-look=1\nos=macos\nfree=18446744073709551615\nproblem=root\n").unwrap();
        assert!(root.problem.unwrap().contains("never runs as root"));
    }
}
