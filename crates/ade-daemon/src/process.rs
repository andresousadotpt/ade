//! The process of one agent, or of one command that the user approved: how it starts, and how it
//! surely ends.
//!
//! It leads its own process group. Its number stays reserved until the process is
//! collected, so the group is always ended before that. Otherwise a signal could reach a
//! stranger that got the same number.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io;
use std::os::fd::{BorrowedFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rustix::io::{Errno, FdFlags, fcntl_setfd};
use rustix::process::{Pid, Signal, WaitId, WaitIdOptions, fchdir, kill_process_group, waitid};
use serde::Deserialize;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, ChildStderr, ChildStdout};
use tokio::sync::{OwnedSemaphorePermit, mpsc, watch};
use tokio_util::sync::CancellationToken;

use crate::acp::{Broken, Lines};
use crate::agents::lock;
use crate::describe::visible_text;
use crate::{environment, log};

/// How long an agent gets to end by itself. The server gives all its tasks 3 seconds.
const GRACE: Duration = Duration::from_millis(1_500);
/// How long output may still arrive after the program has ended.
pub const LAST_OUTPUT: Duration = Duration::from_millis(500);
/// How much of the agent's errors goes to standard error.
const MAX_ERRORS: usize = 64 * 1024;
/// How many messages may wait for an agent that does not read.
const MAX_WAITING: usize = 64;

/// How to start an agent, from the file of `--agents`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Program {
    /// How the agent is called in the app.
    pub name: String,
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    /// The id of the agent's mode that asks for approval.
    pub ask_mode: Option<String>,
    /// A picture of the agent: an SVG file, seen from the folder of the file of `--agents`.
    pub icon: Option<PathBuf>,
    /// The names of variables of this server that the agent needs for its own sign-in.
    #[serde(default)]
    pub env: Vec<String>,
    /// Variables with fixed values, for an agent from the registry.
    #[serde(skip)]
    pub set: BTreeMap<String, String>,
    /// What ADE installed for it.
    #[serde(skip)]
    pub files: Option<Arc<Files>>,
}

/// The installed files of an agent. Everything that runs from them holds this, so that an update
/// takes nothing away from a session.
#[derive(Debug)]
pub struct Files {
    folder: Option<PathBuf>,
    is_old: AtomicBool,
}

impl Files {
    /// Without a folder, something else keeps the files, and ADE only sees whether it runs.
    pub fn new(folder: Option<PathBuf>) -> Arc<Self> {
        Arc::new(Self {
            folder,
            is_old: AtomicBool::new(false),
        })
    }

    /// The folder goes with the last one who uses it.
    pub fn retire(&self) {
        self.is_old.store(true, Ordering::Relaxed);
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        if let Some(folder) = self.folder.take().filter(|_| *self.is_old.get_mut()) {
            // There can be many files, and this can be a thread that others wait for.
            std::thread::spawn(move || {
                if let Err(error) = std::fs::remove_dir_all(&folder) {
                    log(format_args!("cannot remove old files of an agent: {error}"));
                }
            });
        }
    }
}

/// The names of the variables that are only for ADE. No program that it starts may get them.
pub fn own_variables() -> impl Iterator<Item = OsString> {
    std::env::vars_os()
        .map(|(name, _)| name)
        .filter(|name| name.as_encoded_bytes().starts_with(b"ADE_"))
}

/// What happens to the text that an agent writes to standard error.
pub enum Errors {
    /// The start of it goes to this server's standard error.
    Log,
    /// Nobody sees it.
    Hide,
    /// The end of it is kept.
    Keep(Tail),
}

/// The end of what a program wrote.
#[derive(Clone, Default)]
pub struct Tail(Arc<Mutex<Vec<u8>>>);

impl Tail {
    /// Much more than anybody shows, so that a secret that stands at the cut is still found in it.
    const MAX: usize = 64 * 1024;

    fn add(&self, bytes: &[u8]) {
        let mut kept = lock(&self.0);
        kept.extend_from_slice(bytes);
        let more = kept.len().saturating_sub(Self::MAX);
        kept.drain(..more);
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&lock(&self.0)).into_owned()
    }
}

/// A program and everything that it starts. Dropping it ends its process group at once.
pub struct Group {
    child: Child,
    leader: Pid,
    exited: watch::Receiver<bool>,
}

impl Group {
    /// `folder` is an open folder to start in, when the path alone is not safe enough.
    pub fn start(mut command: std::process::Command, folder: Option<OwnedFd>) -> io::Result<Self> {
        command.process_group(0);
        prepare(&mut command, folder)?;
        let child = tokio::process::Command::from(command).spawn()?;
        let leader = child
            .id()
            .and_then(|id| i32::try_from(id).ok())
            .and_then(Pid::from_raw)
            .ok_or_else(|| io::Error::other("the process has no number"))?;
        let (tell, exited) = watch::channel(false);
        std::thread::Builder::new()
            .name("agent-wait".into())
            .stack_size(256 * 1024)
            .spawn(move || {
                end_group_after(leader);
                let _ = tell.send(true);
            })
            .inspect_err(|_| {
                let _ = kill_process_group(leader, Signal::KILL);
            })?;
        Ok(Self {
            child,
            leader,
            exited,
        })
    }

    /// Waits until the leader has ended, and its whole group with it.
    pub fn ended(&self) -> impl Future<Output = ()> + use<> {
        let mut exited = self.exited.clone();
        async move {
            let _ = exited.wait_for(|exited| *exited).await;
        }
    }

    /// Asks the whole group to end, and forces what is left after a moment. Gives the exit code,
    /// unless a signal ended the leader.
    pub async fn end(mut self) -> Option<i32> {
        if !*self.exited.borrow() {
            let _ = kill_process_group(self.leader, Signal::TERM);
        }
        if tokio::time::timeout(GRACE, self.ended()).await.is_err() {
            let _ = kill_process_group(self.leader, Signal::KILL);
            self.ended().await;
        }
        self.child.wait().await.ok()?.code()
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        if !*self.exited.borrow() {
            let _ = kill_process_group(self.leader, Signal::KILL);
        }
    }
}

/// A running agent.
pub struct Process {
    group: Group,
    lines: Lines<ChildStdout>,
    input: mpsc::Sender<Vec<u8>>,
    _files: Option<Arc<Files>>,
    /// Its place among the agents that may run at the same time.
    _slot: OwnedSemaphorePermit,
}

impl Process {
    /// `variables` are added to the clean environment of an agent.
    pub fn start(
        program: &Program,
        folder: &Path,
        variables: &[(&str, &str)],
        slot: OwnedSemaphorePermit,
        errors: Errors,
    ) -> io::Result<Self> {
        let mut command = std::process::Command::new(&program.command);
        command
            .args(&program.args)
            .current_dir(folder)
            .env_clear()
            .envs(variables.iter().copied())
            .envs(environment::for_agent(&program.env))
            .envs(&program.set)
            .env("PWD", folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(match errors {
                Errors::Log | Errors::Keep(_) => Stdio::piped(),
                Errors::Hide => Stdio::null(),
            });
        let mut group = Group::start(command, None)?;
        let missing = || io::Error::other("the process has no streams");

        let (input, mut waiting) = mpsc::channel::<Vec<u8>>(MAX_WAITING);
        let mut stdin = group.child.stdin.take().ok_or_else(missing)?;
        tokio::spawn(async move {
            while let Some(line) = waiting.recv().await {
                if stdin.write_all(&line).await.is_err() {
                    // The agent has gone. The reading side notices it.
                    break;
                }
            }
        });
        let stdout = group.child.stdout.take().ok_or_else(missing)?;
        if let Some(stderr) = group.child.stderr.take() {
            match errors {
                Errors::Keep(tail) => tokio::spawn(keep_errors(tail, stderr)),
                _ => tokio::spawn(copy_errors(program.name.clone(), stderr)),
            };
        }
        Ok(Self {
            group,
            lines: Lines::new(stdout),
            input,
            _files: program.files.clone(),
            _slot: slot,
        })
    }

    pub fn id(&self) -> i32 {
        self.group.leader.as_raw_nonzero().get()
    }

    /// Queues one message. Fails when the agent does not read.
    pub fn send(&self, message: &serde_json::Value) -> Result<(), Broken> {
        let mut line = message.to_string().into_bytes();
        line.push(b'\n');
        self.input.try_send(line).map_err(|_| Broken::Gone)
    }

    /// The next line. Nothing is lost when the caller stops waiting and calls again.
    pub async fn next_line(&mut self) -> Result<Vec<u8>, Broken> {
        let exited = self.group.ended();
        let ended = async move {
            exited.await;
            // Its last output arrives first, and then the end of it. Only a program that left
            // the group could still hold the output open.
            tokio::time::sleep(LAST_OUTPUT).await;
        };
        tokio::select! {
            biased;
            line = self.lines.next() => line,
            () = ended => Err(Broken::Gone),
        }
    }

    /// Ends the agent and everything that it started.
    pub async fn end(self) {
        // Closes the agent's input, which is how a client says goodbye.
        drop(self.input);
        self.group.end().await;
    }
}

/// Waits until the leader of a group exits, and ends what it started, which must not outlive it.
/// Call this before the leader is collected.
pub fn end_group_after(leader: Pid) {
    // NOWAIT: only looks, so that the number of the group stays reserved.
    let options = WaitIdOptions::EXITED | WaitIdOptions::NOWAIT;
    let ended = loop {
        match waitid(WaitId::Pid(leader), options) {
            Err(Errno::INTR) => {}
            ended => break ended,
        }
    };
    if ended.is_ok() {
        let _ = kill_process_group(leader, Signal::KILL);
    }
}

/// Runs a program to its end, and keeps the end of its errors. Gives its exit code. Nothing when a
/// signal ended it, or when `stop` did.
pub async fn run_to_end(
    command: std::process::Command,
    errors: Tail,
    stop: &CancellationToken,
) -> io::Result<Option<i32>> {
    let mut group = Group::start(command, None)?;
    let reading = group
        .child
        .stderr
        .take()
        .map(|stderr| tokio::spawn(keep_errors(errors, stderr)));
    let ended = group.ended();
    tokio::select! {
        () = ended => {}
        () = stop.cancelled() => {}
    }
    let code = group.end().await;
    if let Some(reading) = reading {
        let _ = tokio::time::timeout(LAST_OUTPUT, reading).await;
    }
    Ok(code.filter(|_| !stop.is_cancelled()))
}

/// Starts it without the terminal of this server, so that it can ask the user nothing there.
pub fn without_terminal(command: &mut std::process::Command) {
    // SAFETY: this runs between fork and exec, and makes one system call.
    #[expect(unsafe_code, reason = "the only way to run code between fork and exec")]
    unsafe {
        command.pre_exec(|| {
            rustix::process::setsid()?;
            Ok(())
        });
    }
}

/// Makes sure that the program starts in this folder, if there is one, and that it gets no file of
/// this server except its own three streams. Files are normally marked for this when they are
/// opened, but on a Mac the mark of a socket comes a moment later, and a process that starts in
/// between would keep the socket.
fn prepare(command: &mut std::process::Command, folder: Option<OwnedFd>) -> io::Result<()> {
    let highest = std::fs::read_dir("/dev/fd")?
        .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse::<i32>().ok())
        .max()
        .unwrap_or(0);
    let mark = move || {
        if let Some(folder) = &folder {
            fchdir(folder)?;
        }
        // Files opened since then get the lowest free numbers, so a small margin is enough.
        for number in 3..highest + 256 {
            // SAFETY: the number is used only for this call, which fails if no file has it.
            #[expect(unsafe_code, reason = "the numbers belong to files of other code")]
            let file = unsafe { BorrowedFd::borrow_raw(number) };
            let _ = fcntl_setfd(file, FdFlags::CLOEXEC);
        }
        Ok(())
    };
    // SAFETY: this runs between fork and exec. It only makes system calls: it takes no lock and
    // no memory.
    #[expect(unsafe_code, reason = "the only way to run code between fork and exec")]
    unsafe {
        command.pre_exec(mark);
    }
    Ok(())
}

async fn keep_errors(tail: Tail, mut errors: ChildStderr) {
    let mut buffer = vec![0; 8 * 1024];
    while let Ok(count @ 1..) = errors.read(&mut buffer).await {
        tail.add(&buffer[..count]);
    }
}

/// Copies the start of the agent's errors, and throws the rest away so that it never has to wait.
async fn copy_errors(name: String, mut errors: ChildStderr) {
    let mut buffer = vec![0; 8 * 1024];
    let mut left = MAX_ERRORS;
    while let Ok(count @ 1..) = errors.read(&mut buffer).await {
        if left == 0 {
            continue;
        }
        let shown = count.min(left);
        left -= shown;
        let text = String::from_utf8_lossy(&buffer[..shown]);
        log(format_args!("[{name}] {}", visible_text(text.trim_end())));
        if left == 0 {
            log(format_args!("[{name}] more errors are not shown"));
        }
    }
}
