//! Runs one command that the user approved, with the secrets that it may use.
//!
//! The output goes through the filter before anything else touches it. What is kept is its start and
//! its end, because that is where the reasons are.

use std::io::{ErrorKind, PipeReader, Write, pipe};
use std::os::fd::OwnedFd;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::io::AsyncReadExt;
use tokio::net::unix::pipe::Receiver;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use crate::copies::Running;
use crate::describe::visible_line;
use crate::environment;
use crate::filter::{self, Filter};
use crate::process::{Group, LAST_OUTPUT};
use crate::secret::Secret;

/// What is kept of a long output.
const START: usize = 64 * 1024;
const END: usize = 960 * 1024;
const PIECE: usize = 64 * 1024;
/// After this pause in the output, someone who reads along gets everything that is decided.
const QUIET: Duration = Duration::from_millis(20);

/// More than this cannot be in a pipe when its command ends.
const MAX_PIPE: usize = 1024 * 1024;
/// So long someone waits at most for the output of a program that the command left behind.
const MAX_LATE: Duration = Duration::from_secs(2);

pub struct Job {
    pub command: String,
    /// Opened without following links.
    pub folder: OwnedFd,
    /// The same folder, for programs that want to know its path.
    pub path: PathBuf,
    pub plain: Vec<(String, Arc<Secret>)>,
    pub secrets: Vec<(String, Arc<Secret>)>,
    pub stop: CancellationToken,
    pub time: Duration,
    /// Keeps the folder from being deleted.
    pub in_use: Arc<Running>,
}

/// How a command ended.
pub struct Done {
    /// Nothing when a signal ended it, or when it did not start.
    pub exit_code: Option<i32>,
    /// Nothing when it did not start.
    pub ms: Option<u64>,
    pub hidden: usize,
    /// Without the secrets.
    pub output: String,
    pub stopped: bool,
}

enum End {
    ByItself,
    Stopped,
    TimeIsUp,
}

/// Runs the command to its end. Nothing that it started in its group lives longer.
pub async fn run(job: Job) -> Done {
    let started = Instant::now();
    let secrets = job.secrets.iter();
    let mut filter = Filter::new(secrets.map(|(name, value)| (name.as_str(), &**value)));
    let mut kept = Kept::default();
    let (stop, time) = (job.stop.clone(), job.time);
    let in_use = Arc::clone(&job.in_use);
    // Without the end of the output, its last characters can be the start of a secret.
    let mut cut = true;
    let (exit_code, end) = match start(job) {
        Ok((group, output)) => {
            let end = follow(
                &group,
                output,
                &stop,
                time,
                &mut filter,
                &mut kept,
                &mut cut,
            )
            .await;
            (group.end().await, end)
        }
        Err(error) => {
            kept.push(format!("[ADE cannot start this command: {error}]").as_bytes());
            (None, End::ByItself)
        }
    };
    drop(in_use);
    let mut rest = Vec::new();
    // A program that crashed can have lost the end of its output, too.
    cut |= exit_code.is_none_or(|code| code > 128);
    filter.finish(cut, &mut rest);
    kept.push(&rest);
    let mut output = kept.into_text();
    if matches!(end, End::TimeIsUp) {
        let minutes = time.as_secs().div_ceil(60);
        output.push_str(&format!("\n[ADE ended this command after {minutes} min]"));
    }
    Done {
        exit_code,
        ms: Some(u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)),
        hidden: filter.hidden(),
        output,
        stopped: matches!(end, End::Stopped),
    }
}

fn start(job: Job) -> std::io::Result<(Group, Receiver)> {
    // One pipe for both streams, so that their lines stay in order.
    let (output, input) = pipe()?;
    let mut command = Command::new("/bin/sh");
    let variables = job.plain.iter().chain(&job.secrets);
    command
        .arg("-c")
        .arg(&job.command)
        .env_clear()
        .envs(variables.map(|(name, value)| (name, value.reveal())))
        .envs(environment::clean())
        .env("PWD", &job.path)
        .stdin(Stdio::null())
        .stdout(input.try_clone()?)
        .stderr(input);
    // The command is gone after this, and with it this end of the pipe.
    let group = Group::start(command, Some(job.folder))?;
    Ok((group, Receiver::from_owned_fd(output.into())?))
}

async fn follow(
    group: &Group,
    mut output: Receiver,
    stop: &CancellationToken,
    time: Duration,
    filter: &mut Filter,
    kept: &mut Kept,
    cut: &mut bool,
) -> End {
    let ended = group.ended();
    let ended = async move {
        ended.await;
        // Only a program that left the group can still hold the output open.
        tokio::time::sleep(LAST_OUTPUT).await;
    };
    let limit = tokio::time::sleep(time);
    tokio::pin!(ended, limit);
    let mut piece = Zeroizing::new(vec![0; PIECE]);
    let mut clean = Vec::new();
    let mut open = true;
    loop {
        tokio::select! {
            biased;
            () = stop.cancelled() => return End::Stopped,
            () = &mut limit => return End::TimeIsUp,
            () = &mut ended => return End::ByItself,
            () = group.ended(), if !open => return End::ByItself,
            read = output.read(&mut piece), if open => match read {
                Ok(count @ 1..) => {
                    for part in piece[..count].chunks(filter::PIECE) {
                        filter.push(part, &mut clean);
                        kept.push(&clean);
                        clean.clear();
                        // So that a stop and the time limit count between two parts.
                        tokio::task::yield_now().await;
                        if stop.is_cancelled() || limit.is_elapsed() {
                            break;
                        }
                    }
                }
                // It can go on without its output.
                end => {
                    open = false;
                    *cut = end.is_err();
                }
            },
        }
    }
}

// ---- For someone who reads along ----

/// A command of a terminal, without a shell around it.
pub struct LiveJob {
    pub command: Vec<String>,
    /// Opened without following links.
    pub folder: OwnedFd,
    pub path: PathBuf,
    pub plain: Vec<(String, Arc<Secret>)>,
    pub secrets: Vec<(String, Arc<Secret>)>,
    /// The server stops.
    pub stop: CancellationToken,
    /// Keeps the folder from being deleted.
    pub in_use: Arc<Running>,
}

/// What a terminal hears about its command.
pub enum Part {
    /// For the user to read.
    Note(String),
    Output(Vec<u8>),
    Errors(Vec<u8>),
    /// The exit code. Nothing when a signal ended it.
    End(Option<i32>),
    /// It did not run, with the reason.
    NotRun(String),
}

impl Part {
    /// One byte for the kind, four for the length, and the content.
    pub fn into_bytes(self) -> Vec<u8> {
        let (kind, content) = match self {
            Self::Note(text) => (1, text.into_bytes()),
            Self::Output(bytes) => (2, bytes),
            Self::Errors(bytes) => (3, bytes),
            Self::End(code) => (4, serde_json::json!({ "code": code }).to_string().into()),
            Self::NotRun(problem) => (5, problem.into_bytes()),
        };
        let length = u32::try_from(content.len()).expect("parts of an output are small");
        let mut bytes = vec![kind];
        bytes.extend_from_slice(&length.to_be_bytes());
        bytes.extend(content);
        bytes
    }
}

/// Runs the command until it ends, or until nobody reads its output any more. Gives the exit code.
/// An error is for the user to read.
pub async fn live(job: LiveJob, out: &mpsc::Sender<Part>) -> Result<Option<i32>, String> {
    let _in_use = job.in_use;
    let problem = |error: std::io::Error| {
        let name = visible_line(&job.command[0]).into_owned();
        if error.kind() == ErrorKind::NotFound {
            format!("ADE cannot find {name}. It looks in the PATH of its server, and not in yours")
        } else {
            format!("ADE cannot start {name}: {error}")
        }
    };
    let streams = || -> std::io::Result<_> {
        let (output, from_output) = pipe()?;
        let (errors, from_errors) = pipe()?;
        let mut command = Command::new(&job.command[0]);
        let variables = job.plain.iter().chain(&job.secrets);
        command
            .args(&job.command[1..])
            .env_clear()
            .envs(variables.map(|(name, value)| (name, value.reveal())))
            .envs(environment::clean())
            .env("PWD", &job.path)
            .stdin(Stdio::null())
            .stdout(from_output)
            .stderr(from_errors);
        // The command is gone after this, and with it these ends of the pipes.
        let group = Group::start(command, Some(job.folder))?;
        let open = |pipe: PipeReader| Receiver::from_owned_fd(pipe.into());
        Ok((group, open(output)?, open(errors)?))
    };
    let (group, output, errors) = streams().map_err(problem)?;
    let filter = || {
        let secrets = job.secrets.iter();
        Filter::new(secrets.map(|(name, value)| (name.as_str(), &**value)))
    };
    let (mut of_output, mut of_errors) = (filter(), filter());
    let ended = CancellationToken::new();
    // It can go on without its output, and its output can take longer than it, when the reader is
    // slow.
    let all = async {
        tokio::join!(
            pass_on(output, &mut of_output, Part::Output, out, &ended),
            pass_on(errors, &mut of_errors, Part::Errors, out, &ended),
            async {
                group.ended().await;
                ended.cancel();
            }
        )
    };
    let (output, errors, ()) = tokio::select! {
        all = all => all,
        () = out.closed() => (Read::Broken, Read::Broken, ()),
        () = job.stop.cancelled() => (Read::Broken, Read::Broken, ()),
    };
    let code = group.end().await;
    // A program that crashed can have lost the end of its output.
    let whole = matches!((&output, &errors), (Read::Whole, Read::Whole));
    let cut = !whole || code.is_none_or(|code| code > 128);
    let send = async |part| {
        tokio::select! {
            _ = out.send(part) => {}
            () = job.stop.cancelled() => {}
        }
    };
    for (mut filter, part) in [
        (of_output, Part::Output as fn(Vec<u8>) -> Part),
        (of_errors, Part::Errors),
    ] {
        let mut rest = Vec::new();
        filter.finish(cut, &mut rest);
        if !rest.is_empty() {
            send(part(rest)).await;
        }
    }
    if matches!(output, Read::Left) || matches!(errors, Read::Left) {
        let note = "A program that it started still writes. ADE does not wait for that output";
        send(Part::Note(note.to_owned())).await;
    }
    Ok(code)
}

/// How the reading of a stream ended.
enum Read {
    Whole,
    Broken,
    /// Something that the command left behind goes on writing.
    Left,
}

/// Gives one stream to the reader, without the secrets. After the end of the command, only a program
/// that left its group can still hold the stream open. Then this waits for a short silence.
async fn pass_on(
    mut stream: Receiver,
    filter: &mut Filter,
    part: fn(Vec<u8>) -> Part,
    out: &mpsc::Sender<Part>,
    ended: &CancellationToken,
) -> Read {
    let mut piece = Zeroizing::new(vec![0; filter::PIECE]);
    let mut waits = false;
    let mut late = 0;
    // Without the time in which a slow reader holds this up.
    let mut waited = Duration::ZERO;
    loop {
        let is_late = ended.is_cancelled();
        let since = Instant::now();
        let silence = async {
            ended.cancelled().await;
            tokio::time::sleep(LAST_OUTPUT).await;
        };
        let mut clean = Vec::new();
        tokio::select! {
            biased;
            read = stream.read(&mut piece) => match read {
                Ok(0) => return Read::Whole,
                Ok(count) => {
                    filter.push(&piece[..count], &mut clean);
                    waits = true;
                    if ended.is_cancelled() {
                        late += count;
                    }
                }
                Err(_) => return Read::Broken,
            },
            () = tokio::time::sleep(QUIET), if waits => {
                filter.flush(&mut clean);
                waits = false;
            }
            () = silence => return Read::Broken,
        }
        if is_late {
            waited += since.elapsed();
        }
        if !clean.is_empty() && out.send(part(clean)).await.is_err() {
            return Read::Broken;
        }
        if late > MAX_PIPE || waited > MAX_LATE {
            return Read::Left;
        }
    }
}

/// The start and the end of an output.
#[derive(Default)]
struct Kept {
    start: Vec<u8>,
    end: Vec<u8>,
    left_out: usize,
}

impl Kept {
    fn push(&mut self, more: &[u8]) {
        let (start, end) = more.split_at(more.len().min(START - self.start.len()));
        self.start.extend_from_slice(start);
        self.end.extend_from_slice(end);
        // Not each time, because it moves everything.
        if self.end.len() > 2 * END {
            self.cut();
        }
    }

    fn cut(&mut self) {
        let over = self.end.len().saturating_sub(END);
        self.end.drain(..over);
        self.left_out += over;
    }

    fn into_text(mut self) -> String {
        self.cut();
        if self.left_out > 0 {
            let _ = write!(
                self.start,
                "\n[ADE left out {} bytes here]\n",
                self.left_out
            );
        }
        self.start.append(&mut self.end);
        // SQLite would end the text at a zero.
        String::from_utf8_lossy(&self.start).replace('\0', "\u{fffd}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_output_should_keep_its_start_and_its_end() {
        let mut kept = Kept::default();
        kept.push(b"first");
        for _ in 0..100 {
            kept.push(&[b'x'; 64 * 1024]);
        }
        kept.push(b"last\0");
        let text = kept.into_text();
        assert!(text.starts_with("first") && text.ends_with("last\u{fffd}"));
        assert!(text.contains("[ADE left out "));
        assert!(text.len() < START + END + 100);

        let mut kept = Kept::default();
        kept.push(b"short");
        assert_eq!(kept.into_text(), "short");
    }

    async fn run_here(command: &str, time: Duration, stop: &CancellationToken) -> Done {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().canonicalize().unwrap();
        std::fs::create_dir(path.join("in")).unwrap();
        let secret = |value: &str| Arc::new(Secret::new(value.to_owned()));
        run(Job {
            command: command.to_owned(),
            folder: crate::files::open_inside(&path, std::path::Path::new("in")).unwrap(),
            path: path.join("in"),
            plain: vec![("PORT".into(), secret("4000"))],
            secrets: vec![("TOKEN".into(), secret("made-up-token"))],
            stop: stop.clone(),
            time,
            in_use: Arc::default(),
        })
        .await
    }

    #[tokio::test]
    async fn a_command_should_get_its_variables_and_lose_them_in_the_output() {
        let stop = CancellationToken::new();
        let command = "echo $PORT $TOKEN; echo $TOKEN >&2; basename \"$(pwd -P)\"; \
                       env | cut -d= -f1 | grep -c ^CARGO; read x; exit 3";
        let done = run_here(command, Duration::from_secs(20), &stop).await;
        assert_eq!(done.output, "4000 [TOKEN hidden]\n[TOKEN hidden]\nin\n0\n");
        assert_eq!(
            (done.exit_code, done.hidden, done.stopped),
            (Some(3), 2, false)
        );
    }

    #[tokio::test]
    async fn a_command_should_end_with_everything_that_it_started() {
        // Ignores polite requests, and holds the output open.
        let command = "sh -c 'trap \"\" TERM; echo pid $$; while :; do sleep 0.1; done' & ";
        let alive = |done: &Done| {
            let pid = done.output.split_whitespace().nth(1).unwrap();
            // It was killed. Its number is in use until the system has collected it, which can
            // take a moment on a busy computer.
            let deadline = Instant::now() + Duration::from_secs(5);
            while Instant::now() < deadline {
                let asked = Command::new("kill").args(["-0", pid]).output().unwrap();
                if !asked.status.success() {
                    return false;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            true
        };
        let never = CancellationToken::new();
        let (second, long) = (Duration::from_secs(1), Duration::from_secs(20));
        let short = format!("{command} sleep 0.5");
        let ended = run_here(&short, long, &never).await;
        assert_eq!(ended.exit_code, Some(0));
        assert!(!alive(&ended));

        let endless = format!("{command} sleep 60");
        let slow = run_here(&endless, second, &never).await;
        assert!(
            slow.output
                .ends_with("[ADE ended this command after 1 min]")
        );
        assert!(!alive(&slow) && !slow.stopped);

        // A part of a secret, because the rest did not come in time.
        let part = run_here("printf 'x made-up-'; sleep 60", second, &never).await;
        assert!(part.output.starts_with("x [TOKEN hidden]\n"));

        let stop = CancellationToken::new();
        let (stopped, ()) = tokio::join!(run_here(&endless, long, &stop), async {
            tokio::time::sleep(second).await;
            stop.cancel();
        });
        assert!(stopped.stopped && !alive(&stopped));
    }
}
