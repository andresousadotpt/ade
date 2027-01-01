//! Runs one command that the user approved, with the secrets that it may use.
//!
//! The output goes through the filter before anything else touches it. What is kept is its start and
//! its end, because that is where the reasons are.

use std::io::{Write, pipe};
use std::os::fd::OwnedFd;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::io::AsyncReadExt;
use tokio::net::unix::pipe::Receiver;
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use crate::copies::Running;
use crate::environment;
use crate::filter::{self, Filter};
use crate::process::{Group, LAST_OUTPUT};
use crate::secret::Secret;

/// What is kept of a long output.
const START: usize = 64 * 1024;
const END: usize = 960 * 1024;
const PIECE: usize = 64 * 1024;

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
    pub ms: u64,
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
        ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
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
