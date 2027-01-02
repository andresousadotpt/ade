//! Runs Git without running the programs that a repository asks for.
//!
//! An agent can change the settings of a repository, and ADE runs Git there without asking anyone.
//! So no setting of the repository may make Git start a program. `docs/sessions.md` lists the
//! rules. Settings of the user and of the system are trusted.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{PoisonError, RwLock};
use std::time::Duration;

use rustix::process::{Pid, Signal, kill_process_group};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdout, Command};
use tokio::time::Instant;

use crate::describe::visible_line;
use crate::process::{own_variables, without_terminal};

/// How long everything that one request needs may take.
pub const TIME: Duration = Duration::from_secs(10);
/// How much of an answer or of an error is read.
const MAX_ANSWER: usize = 16 * 1024 * 1024;
pub const TOO_MUCH: &str = "Git gave more than ADE reads";
const MAX_ERROR: usize = 16 * 1024;
const MAX_SHOWN_ERROR: usize = 300;
/// A made-up setting, to find out whether this Git takes settings from the environment.
const CHECK: &str = "ade.check";

/// Why Git gave no answer. The text is for the user to read.
#[derive(Debug)]
pub enum Problem {
    /// Git is not installed, or too old.
    Missing,
    Slow,
    Failed(String),
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing => f.write_str("ADE needs Git 2.31 or newer on this computer"),
            Self::Slow => f.write_str("Git did not finish in time"),
            Self::Failed(reason) => f.write_str(reason),
        }
    }
}

/// Git for one folder, until a moment.
pub struct Git {
    folder: PathBuf,
    /// Settings that win over those of the repository.
    settings: Vec<(OsString, OsString)>,
    until: Instant,
    /// It may reach other computers, in these ways.
    protocols: Option<&'static str>,
    /// The time of new commits, without the time zone of the user.
    now: Option<String>,
    /// Another list of files than the one of the user.
    index: Option<PathBuf>,
    /// The data of the repository, when `folder` stands in for its files.
    data: Option<PathBuf>,
    /// Where new objects go, and where the others are.
    objects: Option<[PathBuf; 2]>,
    /// The settings of all filters, also those of the user.
    filters: BTreeSet<OsString>,
}

/// The copies with code that came from another server. The filters of the user, such as Git LFS,
/// don't run there: that code could tell them what to get, and from where.
static FOREIGN: RwLock<BTreeSet<PathBuf>> = RwLock::new(BTreeSet::new());

/// `top` has no links in it.
pub fn keep_filters_out(top: &Path) {
    let mut all = FOREIGN.write().unwrap_or_else(PoisonError::into_inner);
    all.insert(top.to_owned());
}

/// Whether the code in this folder came from another server.
pub fn is_foreign(folder: &Path) -> bool {
    let all = FOREIGN.read().unwrap_or_else(PoisonError::into_inner);
    folder.ancestors().any(|folder| all.contains(folder))
}

/// What Git knows about a folder.
pub struct Place {
    /// The top folder of the repository, or of a copy of it.
    pub root: PathBuf,
    /// The current commit. Nothing before the first one.
    pub head: Option<String>,
    pub branch: Option<String>,
}

impl Git {
    pub async fn new(folder: &Path, time: Duration) -> Result<Self, Problem> {
        let fixed = [
            (CHECK, "true"),
            ("core.fsmonitor", "false"),
            ("core.hooksPath", "/dev/null"),
            ("submodule.recurse", "false"),
            // It would start a program to check a signature.
            ("log.showSignature", "false"),
            // A file that says which commit follows which, without any proof.
            ("core.commitGraph", "false"),
            // These only change how the answers look.
            ("core.quotePath", "false"),
            ("diff.suppressBlankEmpty", "false"),
        ];
        let mut git = Self {
            folder: folder.to_owned(),
            settings: fixed
                .map(|(name, value)| (name.into(), value.into()))
                .into(),
            until: Instant::now() + time,
            protocols: None,
            now: None,
            index: None,
            data: None,
            objects: None,
            filters: BTreeSet::new(),
        };
        let args = ["config", "-z", "--show-scope", "--get-regexp"];
        let pattern = r"^(ade|core|credential|filter|hook|lfs)\.";
        let found = git.answer(args.into_iter().chain([pattern])).await?;
        let off = programs_off(&found).ok_or(Problem::Missing)?;
        git.settings.extend(off);
        git.filters = filters(&found);
        if is_foreign(folder) {
            git.without_filters();
        }
        Ok(git)
    }

    /// For code from another server, also before it has a folder.
    pub fn without_filters(&mut self) {
        for name in std::mem::take(&mut self.filters) {
            self.settings.push((name, OsString::new()));
        }
    }

    /// New objects go into the first folder. Those in the second one can be read.
    pub fn use_objects(&mut self, new: PathBuf, known: PathBuf) {
        self.objects = Some([new, known]);
    }

    /// Lets it reach other computers, with what the user has set up for that. Nothing may ask the
    /// user anything, because nobody would see it.
    pub fn allow_network(&mut self) {
        self.protocols = Some("https:ssh");
    }

    /// Wins over every setting of the same name.
    pub fn set(&mut self, name: &str, value: &str) {
        self.settings.push((name.into(), value.into()));
    }

    /// New commits say this time, and not where the user is.
    pub fn commit_at(&mut self, ms: i64) {
        self.now = Some(format!("@{} +0000", ms / 1_000));
    }

    /// Works with this list of files, and leaves the one of the user alone.
    pub fn use_index(&mut self, file: PathBuf) {
        self.index = Some(file);
    }

    /// Works with the files in this folder, in place of those of the repository.
    pub fn use_files(&mut self, folder: PathBuf, data: PathBuf) {
        self.folder = folder;
        self.data = Some(data);
    }

    /// More time, for work that is known to be slow.
    pub fn allow(&mut self, time: Duration) {
        self.until = Instant::now() + time;
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    pub fn until(&self) -> Instant {
        self.until
    }

    /// Nothing when the folder does not belong to a repository.
    pub async fn place(&self) -> Result<Option<Place>, Problem> {
        let optional = |answer: Result<Vec<u8>, Problem>| match answer {
            Ok(answer) => Ok(Some(answer)),
            Err(Problem::Failed(_)) => Ok(None),
            Err(problem) => Err(problem),
        };
        let root = optional(self.answer(["rev-parse", "--show-toplevel"]).await)?;
        let Some(root) = root.and_then(|root| one_line(root).canonicalize().ok()) else {
            return Ok(None);
        };
        // The repository can name any folder as its own.
        if !self.folder.starts_with(&root) {
            return Ok(None);
        }
        let head = ["rev-parse", "--verify", "--quiet", "HEAD^{commit}"];
        let branch = ["symbolic-ref", "--short", "--quiet", "HEAD"];
        let text = |line: Vec<u8>| one_line(line).to_string_lossy().into_owned();
        Ok(Some(Place {
            root,
            head: optional(self.answer(head).await)?.map(text),
            branch: optional(self.answer(branch).await)?.map(text),
        }))
    }

    /// Runs Git to its end, and gives what it printed.
    pub async fn answer(
        &self,
        args: impl IntoIterator<Item = impl AsRef<OsStr>>,
    ) -> Result<Vec<u8>, Problem> {
        self.ask(args, None, MAX_ANSWER).await
    }

    /// Like `answer`, with something to read for Git, and with another limit.
    pub async fn ask(
        &self,
        args: impl IntoIterator<Item = impl AsRef<OsStr>>,
        input: Option<&[u8]>,
        most: usize,
    ) -> Result<Vec<u8>, Problem> {
        let from = input.map_or_else(Stdio::null, |_| Stdio::piped());
        let mut running = self.start_with(args, from, Stdio::piped())?;
        let (stdin, errors) = (running.child.stdin.take(), running.child.stderr.take());
        let give = async {
            if let (Some(mut stdin), Some(input)) = (stdin, input) {
                // When it ends early, its own words say why.
                let _ = stdin.write_all(input).await;
            }
        };
        let mut answer = Vec::new();
        let work = async {
            let mut output = (&mut running.output).take(most as u64);
            let reading = output.read_to_end(&mut answer);
            let (read, errors, ()) = tokio::join!(reading, start_of_errors(errors), give);
            if answer.len() >= most {
                // It would wait for ever until somebody reads the rest.
                return Err(Problem::Failed(TOO_MUCH.to_owned()));
            }
            let status = running.child.wait().await;
            match (read, status) {
                (Ok(_), Ok(status)) if status.success() => Ok(()),
                _ => Err(Problem::Failed(reason(&errors))),
            }
        };
        self.in_time(work).await??;
        Ok(answer)
    }

    /// Like `answer`, for a single line.
    pub async fn line(
        &self,
        args: impl IntoIterator<Item = impl AsRef<OsStr>>,
    ) -> Result<String, Problem> {
        let line = one_line(self.answer(args).await?);
        Ok(line.to_string_lossy().into_owned())
    }

    /// Whether Git prints anything at all.
    pub async fn says_anything(
        &self,
        args: impl IntoIterator<Item = impl AsRef<OsStr>>,
    ) -> Result<bool, Problem> {
        let mut running = self.start(args, Stdio::null())?;
        let count = self.in_time(running.output.read(&mut [0])).await?;
        if matches!(count, Ok(1..)) {
            return Ok(true);
        }
        self.end(running).await.map(|()| false)
    }

    /// Starts Git, to read from it while it works.
    pub fn start(
        &self,
        args: impl IntoIterator<Item = impl AsRef<OsStr>>,
        errors: Stdio,
    ) -> Result<Running, Problem> {
        self.start_with(args, Stdio::null(), errors)
    }

    fn start_with(
        &self,
        args: impl IntoIterator<Item = impl AsRef<OsStr>>,
        input: Stdio,
        errors: Stdio,
    ) -> Result<Running, Problem> {
        let mut command = std::process::Command::new("git");
        match self.protocols {
            // Its session is a group, too.
            Some(_) => without_terminal(&mut command),
            None => _ = command.process_group(0),
        }
        let mut command = Command::from(command);
        command
            .args(["--no-pager", "--no-optional-locks"])
            .args(args)
            .current_dir(&self.folder)
            .kill_on_drop(true)
            .stdin(input)
            .stdout(Stdio::piped())
            .stderr(errors);
        let given = std::env::vars_os().map(|(name, _)| name);
        for name in given.filter(|name| name.as_bytes().starts_with(b"GIT_")) {
            command.env_remove(name);
        }
        for name in own_variables() {
            command.env_remove(name);
        }
        command
            .env("PWD", &self.folder)
            .env("LC_ALL", "C")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_NO_LAZY_FETCH", "1")
            // Ways of a project to show another commit than the one with this id.
            .env("GIT_NO_REPLACE_OBJECTS", "1")
            .env("GIT_GRAFT_FILE", "/dev/null")
            // Older versions do not know the line before. No protocol has this name, so this also
            // keeps them from getting anything from elsewhere.
            .env("GIT_ALLOW_PROTOCOL", self.protocols.unwrap_or("none"))
            .env("GIT_CONFIG_COUNT", self.settings.len().to_string());
        for name in ["GIT_AUTHOR_DATE", "GIT_COMMITTER_DATE"] {
            command.envs(self.now.iter().map(|now| (name, now)));
        }
        command.envs(self.index.iter().map(|file| ("GIT_INDEX_FILE", file)));
        if let Some(data) = &self.data {
            command.env("GIT_DIR", data);
            command.env("GIT_WORK_TREE", &self.folder);
        }
        if let Some([new, known]) = &self.objects {
            command.env("GIT_OBJECT_DIRECTORY", new);
            command.env("GIT_ALTERNATE_OBJECT_DIRECTORIES", quoted(known));
        }
        for (index, (name, value)) in self.settings.iter().enumerate() {
            command.env(format!("GIT_CONFIG_KEY_{index}"), name);
            command.env(format!("GIT_CONFIG_VALUE_{index}"), value);
        }
        if self.protocols.is_some() {
            let nobody = "/usr/bin/false";
            command
                .env("GIT_ASKPASS", nobody)
                .env("SSH_ASKPASS", nobody)
                .env("SSH_ASKPASS_REQUIRE", "never")
                .env("GCM_INTERACTIVE", "never");
        }
        let mut child = command.spawn().map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound if self.folder.is_dir() => Problem::Missing,
            _ => Problem::Failed(format!("Git cannot start: {error}")),
        })?;
        let output = child.stdout.take().ok_or(Problem::Missing)?;
        Ok(Running {
            child,
            output: BufReader::with_capacity(64 * 1024, output),
        })
    }

    /// Waits for the end of Git, after all of its output was read.
    pub async fn end(&self, mut running: Running) -> Result<(), Problem> {
        match self.in_time(running.child.wait()).await? {
            Ok(status) if status.success() => Ok(()),
            _ => Err(Problem::Failed(reason(&[]))),
        }
    }

    pub async fn in_time<T>(&self, work: impl Future<Output = T>) -> Result<T, Problem> {
        let work = tokio::time::timeout_at(self.until, work);
        work.await.map_err(|_| Problem::Slow)
    }
}

/// Git at work. Dropping it ends it, with every program that it started.
pub struct Running {
    child: Child,
    pub output: BufReader<ChildStdout>,
}

impl Drop for Running {
    fn drop(&mut self) {
        // Nothing once it has ended and its number may belong to another program.
        let group = self.child.id().and_then(|id| i32::try_from(id).ok());
        if let Some(group) = group.and_then(Pid::from_raw) {
            let _ = kill_process_group(group, Signal::KILL);
        }
    }
}

/// Finds the settings of the repository that name a program, and gives the settings that put those
/// of the user and the system back in their place. Nothing if this Git is too old.
fn programs_off(found: &[u8]) -> Option<Vec<(OsString, OsString)>> {
    let mut checked = false;
    let mut trusted: BTreeMap<&[u8], Vec<&[u8]>> = BTreeMap::new();
    let mut from_repository = BTreeSet::new();
    let mut hooks = BTreeSet::new();
    let mut parts = found.split(|&byte| byte == 0);
    while let (Some(scope), Some(setting)) = (parts.next(), parts.next()) {
        // Without a value, a setting is on.
        let end = setting.iter().position(|&byte| byte == b'\n');
        let (name, value) = match end {
            Some(end) => (&setting[..end], &setting[end + 1..]),
            None => (setting, &b"true"[..]),
        };
        if let Some(hook) = hook_of(name) {
            hooks.insert(hook);
        }
        match scope {
            b"command" => checked |= name == CHECK.as_bytes(),
            // Apple's Git has settings of its own, and says `unknown` for them.
            b"system" | b"global" | b"unknown" => trusted.entry(name).or_default().push(value),
            _ if names_program(name) => {
                from_repository.insert(name);
            }
            _ => {}
        }
    }
    let mut off = Vec::new();
    for name in from_repository {
        // Empty means none or off, and forgets earlier values of a setting that has several.
        let values = trusted.remove(name).unwrap_or_default();
        for value in std::iter::once(&b""[..]).chain(values) {
            let text = |bytes: &[u8]| OsStr::from_bytes(bytes).to_owned();
            off.push((text(name), text(value)));
        }
    }
    // `core.hooksPath` turns off only the hooks that are files. Since 2.54, settings can be hooks.
    for hook in hooks {
        for (key, value) in [("event", ""), ("enabled", "false")] {
            let name = [b"hook.", hook, b".", key.as_bytes()].concat();
            off.push((OsString::from_vec(name), value.into()));
        }
    }
    checked.then_some(off)
}

/// One path in a list of several. Otherwise a `:` in it would end it.
fn quoted(path: &Path) -> OsString {
    let mut text = vec![b'"'];
    for &byte in path.as_os_str().as_bytes() {
        if matches!(byte, b'"' | b'\\') {
            text.push(b'\\');
        }
        text.push(byte);
    }
    text.push(b'"');
    OsString::from_vec(text)
}

/// What turns off every filter: with empty settings, and without the one that says it is needed.
fn filters(found: &[u8]) -> BTreeSet<OsString> {
    let settings = found.split(|&byte| byte == 0).skip(1).step_by(2);
    let names = settings.filter_map(|setting| setting.split(|&byte| byte == b'\n').next());
    let filters = names.filter(|name| name.to_ascii_lowercase().starts_with(b"filter."));
    filters
        .map(|name| OsStr::from_bytes(name).to_owned())
        .collect()
}

/// The name in `hook.<name>.<key>`. It can have dots of its own.
fn hook_of(setting: &[u8]) -> Option<&[u8]> {
    let rest = setting.strip_prefix(b"hook.")?;
    let end = rest.iter().rposition(|&byte| byte == b'.')?;
    Some(&rest[..end])
}

/// Whether a setting can make Git, or Git LFS as a filter of the user, start a program during the
/// few things that ADE asks for. The other settings that can are turned off by options and by
/// `Git::new`.
fn names_program(name: &[u8]) -> bool {
    let name = String::from_utf8_lossy(name).to_lowercase();
    let lfs = ["extension", "customtransfer", "standalonetransferagent"];
    name.starts_with("filter.")
        || name.starts_with("credential.") && name.ends_with(".helper")
        || name.starts_with("lfs.") && lfs.iter().any(|part| name.contains(part))
        || ["core.sshcommand", "core.askpass", "core.gitproxy"].contains(&name.as_str())
}

fn one_line(mut line: Vec<u8>) -> PathBuf {
    if line.last() == Some(&b'\n') {
        line.pop();
    }
    OsString::from_vec(line).into()
}

/// Keeps the start, and throws the rest away so that Git never has to wait.
async fn start_of_errors(errors: Option<impl AsyncRead + Unpin>) -> Vec<u8> {
    let mut kept = Vec::new();
    let Some(mut errors) = errors else {
        return kept;
    };
    let mut buffer = [0; 1024];
    while let Ok(count @ 1..) = errors.read(&mut buffer).await {
        let room = MAX_ERROR - kept.len();
        kept.extend_from_slice(&buffer[..count.min(room)]);
    }
    kept
}

/// Git's own words about why it failed.
fn reason(errors: &[u8]) -> String {
    let errors = String::from_utf8_lossy(errors);
    let said = errors.lines().rev().find_map(|line| {
        ["fatal: ", "error: "]
            .iter()
            .find_map(|p| line.strip_prefix(p))
    });
    match said {
        Some(said) => visible_line(said).chars().take(MAX_SHOWN_ERROR).collect(),
        None => "Git reported an error".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_of_the_repository_should_give_way_to_those_of_the_user() {
        let found = b"command\0ade.check\ntrue\0\
            global\0filter.lfs.clean\ngit-lfs clean\0\
            global\0credential.helper\none\0\
            global\0credential.helper\ntwo\0\
            local\0filter.lfs.clean\nevil\0\
            local\0filter.a=b.c.required\0\
            local\0lfs.CustomTransfer.x.path\nevil\0\
            worktree\0credential.helper\nevil\0\
            local\0hook.a.b.command\nevil\0\
            local\0core.bare\nfalse\0";
        let off = programs_off(found).unwrap();
        let off: Vec<_> = off
            .iter()
            .map(|(name, value)| (name.to_str().unwrap(), value.to_str().unwrap()))
            .collect();
        assert_eq!(
            off,
            [
                ("credential.helper", ""),
                ("credential.helper", "one"),
                ("credential.helper", "two"),
                ("filter.a=b.c.required", ""),
                ("filter.lfs.clean", ""),
                ("filter.lfs.clean", "git-lfs clean"),
                ("lfs.CustomTransfer.x.path", ""),
                ("hook.a.b.event", ""),
                ("hook.a.b.enabled", "false"),
            ]
        );
        assert!(programs_off(b"local\0filter.x.clean\nevil\0").is_none());
    }
}
