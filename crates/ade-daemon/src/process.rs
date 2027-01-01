//! The process of one agent: how it starts, and how it surely ends.
//!
//! The agent leads its own process group. Its number stays reserved until the process is
//! collected, so the group is always ended before that. Otherwise a signal could reach a
//! stranger that got the same number.

use std::ffi::OsString;
use std::io;
use std::os::fd::BorrowedFd;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use rustix::io::{Errno, FdFlags, fcntl_setfd};
use rustix::process::{Pid, Signal, WaitId, WaitIdOptions, kill_process_group, waitid};
use serde::Deserialize;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, ChildStderr, ChildStdout};
use tokio::sync::{OwnedSemaphorePermit, mpsc, watch};

use crate::acp::{Broken, Lines};
use crate::describe::visible_text;
use crate::log;

/// How long an agent gets to end by itself. The server gives all its tasks 3 seconds.
const GRACE: Duration = Duration::from_millis(1_500);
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
}

/// A running agent. Dropping it ends its process group at once.
pub struct Process {
    child: Child,
    group: Pid,
    lines: Lines<ChildStdout>,
    input: mpsc::Sender<Vec<u8>>,
    exited: watch::Receiver<bool>,
    /// Its place among the agents that may run at the same time.
    _slot: OwnedSemaphorePermit,
}

impl Process {
    pub fn start(
        program: &Program,
        folder: &Path,
        slot: OwnedSemaphorePermit,
        errors: Errors,
    ) -> io::Result<Self> {
        let mut command = std::process::Command::new(&program.command);
        command
            .args(&program.args)
            .current_dir(folder)
            .env("PWD", folder)
            .process_group(0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(match errors {
                Errors::Log => Stdio::piped(),
                Errors::Hide => Stdio::null(),
            });
        for variable in own_variables() {
            command.env_remove(variable);
        }
        close_other_files(&mut command)?;

        let mut child = tokio::process::Command::from(command).spawn()?;
        let missing = || io::Error::other("the process has no number or streams");
        let group = child
            .id()
            .and_then(|id| i32::try_from(id).ok())
            .and_then(Pid::from_raw)
            .ok_or_else(missing)?;
        let (tell, exited) = watch::channel(false);
        std::thread::Builder::new()
            .name("agent-wait".into())
            .stack_size(256 * 1024)
            .spawn(move || {
                end_group_after(group);
                let _ = tell.send(true);
            })
            .inspect_err(|_| {
                let _ = kill_process_group(group, Signal::KILL);
            })?;

        let (input, mut waiting) = mpsc::channel::<Vec<u8>>(MAX_WAITING);
        let mut stdin = child.stdin.take().ok_or_else(missing)?;
        tokio::spawn(async move {
            while let Some(line) = waiting.recv().await {
                if stdin.write_all(&line).await.is_err() {
                    // The agent has gone. The reading side notices it.
                    break;
                }
            }
        });
        let stdout = child.stdout.take().ok_or_else(missing)?;
        if let Some(stderr) = child.stderr.take() {
            tokio::spawn(copy_errors(program.name.clone(), stderr));
        }
        Ok(Self {
            child,
            group,
            lines: Lines::new(stdout),
            input,
            exited,
            _slot: slot,
        })
    }

    pub fn id(&self) -> i32 {
        self.group.as_raw_nonzero().get()
    }

    /// Queues one message. Fails when the agent does not read.
    pub fn send(&self, message: &serde_json::Value) -> Result<(), Broken> {
        let mut line = message.to_string().into_bytes();
        line.push(b'\n');
        self.input.try_send(line).map_err(|_| Broken::Gone)
    }

    /// The next line. Nothing is lost when the caller stops waiting and calls again.
    pub async fn next_line(&mut self) -> Result<Vec<u8>, Broken> {
        let mut exited = self.exited.clone();
        let ended = async move {
            let _ = exited.wait_for(|exited| *exited).await;
            // Its last output arrives first, and then the end of it. Only a program that left
            // the group could still hold the output open.
            tokio::time::sleep(Duration::from_millis(500)).await;
        };
        tokio::select! {
            biased;
            line = self.lines.next() => line,
            () = ended => Err(Broken::Gone),
        }
    }

    /// Asks the whole group to end, and forces what is left after a moment.
    pub async fn end(mut self) {
        // Closes the agent's input, which is how a client says goodbye.
        self.input = mpsc::channel(1).0;
        if !*self.exited.borrow() {
            let _ = kill_process_group(self.group, Signal::TERM);
        }
        let mut exited = self.exited.clone();
        if tokio::time::timeout(GRACE, exited.wait_for(|exited| *exited))
            .await
            .is_err()
        {
            let _ = kill_process_group(self.group, Signal::KILL);
            let _ = exited.wait_for(|exited| *exited).await;
        }
        let _ = self.child.wait().await;
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        if !*self.exited.borrow() {
            let _ = kill_process_group(self.group, Signal::KILL);
        }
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

/// Makes sure that the agent gets no file of this server except its own three streams. Files are
/// normally marked for this when they are opened, but on a Mac the mark of a socket comes a moment
/// later, and a process that starts in between would keep the socket.
fn close_other_files(command: &mut std::process::Command) -> io::Result<()> {
    let highest = std::fs::read_dir("/dev/fd")?
        .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse::<i32>().ok())
        .max()
        .unwrap_or(0);
    let mark = move || {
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
