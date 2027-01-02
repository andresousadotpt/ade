//! Real terminals.
//!
//! Each terminal has three threads, because reading, writing and waiting all block:
//! the reader stops while [`WINDOW`] bytes wait for the app, the writer types what the app sent,
//! and the waiter notices when the shell ends.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};
use rustix::process::{Pid, Signal, kill_process};
use serde::Deserialize;
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use tokio::sync::{Notify, watch};
use tokio_util::task::TaskTracker;
use tokio_util::task::task_tracker::TaskTrackerToken;

use crate::describe::{shorten, visible_line};
use crate::log;
use crate::process::{end_group_after, own_variables};

/// How much output may wait for `term_ack`.
const WINDOW: usize = 1024 * 1024;
/// How much typed or pasted text may wait for the program in the terminal.
const MAX_INPUT: usize = 1024 * 1024;
/// How long programs get to end by themselves after the terminal closes.
const GRACE: Duration = Duration::from_millis(500);
/// Send at once when this much output waits.
pub const FULL_MESSAGE: usize = 64 * 1024;

/// Numbered, coloured lines without end.
const FLOOD: &str = r#"BEGIN { for (;;) printf "\033[32m%09d\033[0m \033[1mbuoy::queue\033[0m saved batch %d in %d ms, próxima página 次\n", ++n, n % 977, n % 89 }"#;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Shell,
    Flood,
}

impl Mode {
    pub fn command(self) -> CommandBuilder {
        let command = match self {
            Self::Shell => CommandBuilder::new_default_prog(),
            Self::Flood => {
                let mut command = CommandBuilder::new("awk");
                command.arg(FLOOD);
                command
            }
        };
        prepared(command)
    }
}

/// A program with its arguments, without a shell. It gets the variables of `clean` and `env`, and
/// none of this server.
pub fn program(
    command: &[String],
    clean: Vec<(OsString, OsString)>,
    env: &BTreeMap<String, String>,
    folder: &Path,
) -> CommandBuilder {
    let command = command.iter().map(OsString::from).collect();
    let mut command = CommandBuilder::from_argv(command);
    command.env_clear();
    for (name, value) in clean {
        command.env(name, value);
    }
    let mut command = prepared(command);
    command.cwd(folder);
    command.env("PWD", folder);
    for (name, value) in env {
        command.env(name, value);
    }
    command
}

fn prepared(mut command: CommandBuilder) -> CommandBuilder {
    command.env("TERM", "xterm-256color");
    command.env("COLORTERM", "truecolor");
    for variable in own_variables() {
        command.env_remove(variable);
    }
    command
}

/// What has ended in a terminal.
#[derive(Clone, Copy, Default)]
pub struct Ended {
    /// Every program in it.
    pub dead: bool,
    /// The program that it was opened for, with this exit code, before anyone closed the terminal.
    pub code: Option<u32>,
    /// The socket took the exit code, after all of the output.
    pub reported: bool,
    /// Someone closed the terminal.
    pub closed: bool,
}

#[derive(Default)]
struct State {
    input: Vec<u8>,
    output: Vec<u8>,
    /// Bytes read from the terminal that the app has not confirmed.
    unacked: usize,
    /// The app closed the terminal. Output is read and thrown away.
    closing: bool,
    /// Every program in the terminal has ended.
    dead: bool,
    end_of_output: bool,
    exit_code: Option<u32>,
}

/// The part of a terminal that its threads and the socket share.
pub struct Screen {
    state: Mutex<State>,
    changed: Condvar,
    /// Tells the socket that there is something to send.
    ready: Arc<Notify>,
    ended: watch::Sender<Ended>,
    /// None after the terminal closed.
    master: Mutex<Option<Box<dyn MasterPty + Send>>>,
    shell: Option<Pid>,
}

/// What the socket should do for a terminal now.
pub enum Output {
    Nothing,
    /// Output waits, but not enough to send before the pause between messages ends.
    Waiting,
    Bytes(Vec<u8>),
    Exited(u32),
}

impl Screen {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wait_while(&self, condition: impl FnMut(&mut State) -> bool) -> MutexGuard<'_, State> {
        self.changed
            .wait_while(self.lock(), condition)
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Follows how the terminal ends. The first change comes at once.
    pub fn watch(&self) -> watch::Receiver<Ended> {
        let mut ended = self.ended.subscribe();
        ended.mark_changed();
        ended
    }

    /// The command that runs in front of the shell, as the system knows it. None when it is the shell
    /// itself, or when nobody can say.
    pub fn in_front(&self) -> Option<String> {
        let master = self.master.lock().unwrap_or_else(PoisonError::into_inner);
        let leader = master.as_ref()?.process_group_leader()?;
        drop(master);
        if self.shell.is_some_and(|shell| shell.as_raw_pid() == leader) {
            return None;
        }
        let leader = sysinfo::Pid::from_u32(leader.try_into().ok()?);
        let mut system = System::new().ok()?;
        let kind = ProcessRefreshKind::nothing()
            .with_cmd(UpdateKind::Always)
            .without_tasks();
        system.refresh_processes_specifics(ProcessesToUpdate::Some(&[leader]), true, kind);
        let words = system.process(leader)?.cmd().iter();
        called(&words.map(|word| word.to_string_lossy()).collect::<Vec<_>>())
    }

    /// Takes the waiting output. `pause_over` says whether a small message may go now.
    pub fn take(&self, pause_over: bool) -> Output {
        let mut state = self.lock();
        if state.output.is_empty() {
            return match state.exit_code {
                Some(code) if state.end_of_output => {
                    self.ended.send_modify(|ended| ended.reported = true);
                    Output::Exited(code)
                }
                _ => Output::Nothing,
            };
        }
        if pause_over || state.end_of_output || state.output.len() >= FULL_MESSAGE {
            Output::Bytes(std::mem::take(&mut state.output))
        } else {
            Output::Waiting
        }
    }
}

/// A terminal. Dropping it ends every program in it.
pub struct Terminal {
    screen: Arc<Screen>,
    tty: PathBuf,
    shell: Option<Pid>,
    /// Lets the server wait for the clean-up before it ends.
    clean_up: Option<TaskTrackerToken>,
}

impl Terminal {
    pub fn open(
        command: CommandBuilder,
        cols: u16,
        rows: u16,
        ready: Arc<Notify>,
        tasks: &TaskTracker,
    ) -> Result<Self> {
        let pair = native_pty_system().openpty(size(cols, rows)?)?;
        let tty = pair.master.tty_name().context("the terminal has no name")?;

        let mut reader = pair.master.try_clone_reader()?;
        let mut writer = pair.master.take_writer()?;
        let mut child = pair.slave.spawn_command(command)?;
        // Otherwise this process keeps the terminal open, and its output never ends.
        drop(pair.slave);

        let shell = child
            .process_id()
            .and_then(|id| i32::try_from(id).ok())
            .and_then(Pid::from_raw);
        let screen = Arc::new(Screen {
            state: Mutex::default(),
            changed: Condvar::new(),
            ready,
            ended: watch::Sender::default(),
            master: Mutex::new(Some(pair.master)),
            shell,
        });
        let terminal = Self {
            screen: Arc::clone(&screen),
            tty: tty.clone(),
            shell,
            clean_up: Some(tasks.token()),
        };

        let shared = Arc::clone(&screen);
        spawn("term-read", move || read_loop(&mut *reader, &shared))?;

        let shared = Arc::clone(&screen);
        spawn("term-write", move || {
            loop {
                let mut state = shared.wait_while(|s| s.input.is_empty() && !s.dead);
                // `writer` types a newline and Ctrl-D when it is dropped. While the shell is
                // alive, that would run a command that the user has not finished typing.
                if state.dead {
                    return;
                }
                let input = std::mem::take(&mut state.input);
                drop(state);
                // This fails only when the terminal is gone, and then `dead` follows.
                let _ = writer.write_all(&input);
            }
        })?;

        spawn("term-wait", move || {
            // A Mac takes the terminal away from all programs when the first one ends. After that,
            // `end_programs` cannot find them.
            if let Some(shell) = shell {
                end_group_after(shell);
            }
            let code = child.wait().map_or(1, |status| status.exit_code());
            // Set first: from here on, the number of the shell process may be used again.
            screen.lock().exit_code = Some(code);
            end_programs(&tty, None);
            let closing = {
                let mut state = screen.lock();
                state.dead = true;
                state.closing
            };
            screen.ended.send_modify(|ended| {
                // If someone closes the terminal, that thread may still wait for some programs.
                ended.dead |= !closing;
                ended.code = Some(code);
            });
            screen.changed.notify_all();
            screen.ready.notify_one();
        })?;
        Ok(terminal)
    }

    pub fn screen(&self) -> Arc<Screen> {
        Arc::clone(&self.screen)
    }

    /// The shell has ended. Some of its output may still be on the way.
    pub fn has_exited(&self) -> bool {
        self.screen.lock().exit_code.is_some()
    }

    /// The shell has ended and all of its output was read, so nothing is lost by dropping this.
    pub fn is_finished(&self) -> bool {
        let state = self.screen.lock();
        state.exit_code.is_some() && state.end_of_output
    }

    pub fn input(&self, data: &str) -> Result<()> {
        let mut state = self.screen.lock();
        if state.input.len() + data.len() > MAX_INPUT {
            bail!("the program in this terminal is not reading its input");
        }
        state.input.extend_from_slice(data.as_bytes());
        self.screen.changed.notify_all();
        Ok(())
    }

    pub fn ack(&self, bytes: usize) {
        let mut state = self.screen.lock();
        state.unacked = state.unacked.saturating_sub(bytes);
        self.screen.changed.notify_all();
    }

    pub fn resize(&self, cols: u16, rows: u16) -> Result<()> {
        let master = self.screen.master.lock();
        if let Some(master) = master.unwrap_or_else(PoisonError::into_inner).as_ref() {
            master.resize(size(cols, rows)?)?;
        }
        Ok(())
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        self.screen.lock().closing = true;
        self.screen.ended.send_modify(|ended| ended.closed = true);
        self.screen.changed.notify_all();

        let screen = Arc::clone(&self.screen);
        let master = self.screen.master.lock();
        let master = master.unwrap_or_else(PoisonError::into_inner).take();
        let clean_up = self.clean_up.take();
        let (tty, shell) = (std::mem::take(&mut self.tty), self.shell);
        let cleaning = spawn("term-close", move || {
            let shell = shell.filter(|_| screen.lock().exit_code.is_none());
            end_programs(&tty, shell);
            screen.lock().dead = true;
            screen.ended.send_modify(|ended| ended.dead = true);
            screen.changed.notify_all();
            drop(master);
            drop(clean_up);
        });
        if let Err(error) = cleaning {
            log(format_args!("cannot clean up a terminal: {error}"));
        }
    }
}

fn read_loop(reader: &mut dyn Read, screen: &Screen) {
    let mut buffer = vec![0; FULL_MESSAGE];
    loop {
        let state = screen.wait_while(|s| s.unacked >= WINDOW && !s.closing);
        let room = if state.closing {
            buffer.len()
        } else {
            buffer.len().min(WINDOW - state.unacked)
        };
        drop(state);

        let count = match reader.read(&mut buffer[..room]) {
            Ok(0) => break,
            Ok(count) => count,
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        let mut state = screen.lock();
        if state.closing {
            continue;
        }
        let before = state.output.len();
        state.output.extend_from_slice(&buffer[..count]);
        state.unacked += count;
        // macOS gives about 1 KB for each read, so wake the socket only when that changes
        // what it can do.
        if before == 0 || (before < FULL_MESSAGE && state.output.len() >= FULL_MESSAGE) {
            screen.ready.notify_one();
        }
    }
    screen.lock().end_of_output = true;
    screen.ready.notify_one();
}

/// Programs that run another one, which has the name that people know.
const RUNNERS: [&str; 11] = [
    "node", "nodejs", "bun", "deno", "python", "python3", "ruby", "perl", "sh", "bash", "zsh",
];
/// Of a command in a tab, in characters, with the mark for what is missing.
const MAX_CALLED: usize = 60;

/// What someone typed to start this, as near as the system can say: `node /usr/bin/pnpm dev` is
/// `pnpm dev`.
fn called(words: &[impl AsRef<str>]) -> Option<String> {
    let name = |word: &str| word.rsplit('/').next().unwrap_or(word).to_owned();
    let words: Vec<_> = words.iter().map(AsRef::as_ref).collect();
    let (first, rest) = words.split_first()?;
    let first = name(first.trim_start_matches('-'));
    let (first, rest) = match rest.split_first() {
        Some((script, rest)) if RUNNERS.contains(&first.as_str()) && script.contains('/') => {
            let script = name(script);
            let bare = [".js", ".cjs", ".mjs"]
                .iter()
                .find_map(|end| script.strip_suffix(end));
            (bare.unwrap_or(&script).to_owned(), rest)
        }
        _ => (first, rest),
    };
    let all = [&[first.as_str()], rest].concat().join(" ");
    let all = shorten(visible_line(all.trim()).into_owned(), MAX_CALLED - 1);
    (!all.is_empty()).then_some(all)
}

/// Asks every program on `tty` to end, then forces those that remain. `shell` is used as well,
/// in case the list of programs is not available.
fn end_programs(tty: &Path, shell: Option<Pid>) {
    let mut programs = programs_on(tty);
    if programs.is_empty() {
        programs.extend(shell);
    }
    for &program in &programs {
        let _ = kill_process(program, Signal::HUP);
    }
    let deadline = Instant::now() + GRACE;
    while !programs.is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
        programs.retain(|&program| rustix::process::test_kill_process(program).is_ok());
    }
    for program in programs.into_iter().chain(programs_on(tty)) {
        let _ = kill_process(program, Signal::KILL);
    }
}

/// The programs whose terminal is `tty`, including those in the background.
fn programs_on(tty: &Path) -> Vec<Pid> {
    let name = tty.strip_prefix("/dev").unwrap_or(tty);
    let listed = std::process::Command::new("ps")
        .args(["-o", "pid=", "-t"])
        .arg(name)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    match listed {
        Ok(listed) => String::from_utf8_lossy(&listed.stdout)
            .split_whitespace()
            .filter_map(|pid| pid.parse().ok().and_then(Pid::from_raw))
            .collect(),
        Err(error) => {
            log(format_args!(
                "cannot list the programs in {name:?}: {error}"
            ));
            Vec::new()
        }
    }
}

fn size(cols: u16, rows: u16) -> Result<PtySize> {
    if cols == 0 || rows == 0 {
        bail!("a terminal needs at least 1 column and 1 row");
    }
    Ok(PtySize {
        rows,
        cols,
        ..PtySize::default()
    })
}

fn spawn(name: &str, work: impl FnOnce() + Send + 'static) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name(name.to_owned())
        .stack_size(256 * 1024)
        .spawn(work)
        .map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn program_should_have_the_name_that_somebody_typed() {
        let called = |line: &str| called(&line.split(' ').collect::<Vec<_>>());
        assert_eq!(called("node /usr/local/bin/pnpm dev").unwrap(), "pnpm dev");
        assert_eq!(
            called("/opt/node /work/node_modules/vite/bin/vite.js --port 3000").unwrap(),
            "vite --port 3000"
        );
        assert_eq!(called("/usr/bin/vim orders.ts").unwrap(), "vim orders.ts");
        assert_eq!(
            called("python3 -m http.server").unwrap(),
            "python3 -m http.server"
        );
        assert_eq!(
            called(&"x".repeat(500)).unwrap().chars().count(),
            MAX_CALLED
        );
        assert!(!called("a\u{202e}b").unwrap().contains('\u{202e}'));
        assert_eq!(called(""), None);
    }
}
