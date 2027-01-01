//! A tool server that runs as a program on this computer. Messages are lines.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::{OwnedSemaphorePermit, oneshot};
use tokio::time::{Instant, sleep_until, timeout};
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use super::Problem;
use super::talk::{About, Fail, Next, hello, meta, read_hello, result, what_next};
use crate::agents::lock;
use crate::codehosts::is_small;
use crate::describe::visible_text;
use crate::filter::Filter;
use crate::process::{Errors, Process, Program, Tail};
use crate::secret::Secret;

/// How long a program gets for its first answer. It can have to load itself first.
const FIRST: Duration = Duration::from_secs(120);
/// How long one that doesn't know the newest question may stay silent.
const SILENT: Duration = Duration::from_secs(10);
/// It ends after this time without a call.
const IDLE: Duration = Duration::from_secs(10 * 60);

/// How much of its last words the user sees.
const MAX_LAST: usize = 2 * 1024;

/// The calls that wait for an answer. None: the program is ending, and takes no more.
type Calls = Arc<Mutex<Option<HashMap<u64, oneshot::Sender<Value>>>>>;

pub struct Running {
    calls: Calls,
    input: tokio::sync::mpsc::Sender<Value>,
    last_id: AtomicU64,
    used: Arc<Mutex<Instant>>,
    about: About,
    modern: bool,
    end: CancellationToken,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.end.cancel();
    }
}

/// What is needed to start one.
pub struct Start<'a> {
    pub program: Program,
    pub folder: &'a Path,
    pub variables: Vec<(&'a str, &'a Secret)>,
    pub slot: OwnedSemaphorePermit,
    /// The program ends with this.
    pub stop: CancellationToken,
    pub tasks: &'a TaskTracker,
}

impl Running {
    /// Starts it, and waits until it is ready.
    pub async fn start(start: Start<'_>) -> Result<Self, Problem> {
        let given: Vec<_> = start
            .variables
            .iter()
            .map(|(name, value)| (*name, value.reveal()))
            .collect();
        let tail = Tail::default();
        let process = Process::start(
            &start.program,
            start.folder,
            &given,
            start.slot,
            Errors::Keep(tail.clone()),
        );
        let said = |text: &str| {
            let mut filter = Filter::new(start.variables.iter().copied());
            // Cut after that. Before, only the end of a secret could be left.
            let text = visible_text(filter.clean(text).trim()).into_owned();
            last_part(&text, MAX_LAST).to_owned()
        };
        let process = process.map_err(|error| Problem::Program(said(&error.to_string())))?;
        let end = start.stop.child_token();
        let (input, waiting) = tokio::sync::mpsc::channel(64);
        let calls: Calls = Arc::new(Mutex::new(Some(HashMap::new())));
        let used = Arc::new(Mutex::new(Instant::now()));
        start.tasks.spawn(serve(
            process,
            waiting,
            Arc::clone(&calls),
            Arc::clone(&used),
            end.clone(),
        ));
        let mut running = Self {
            calls,
            input,
            last_id: AtomicU64::new(0),
            used,
            about: About::default(),
            modern: true,
            end,
        };
        match timeout(FIRST, running.meet()).await {
            Ok(Ok(())) => Ok(running),
            Ok(Err(Problem::Unsure | Problem::Unreachable)) | Err(_) => {
                // Its last words can still be on their way.
                tokio::time::sleep(Duration::from_millis(100)).await;
                Err(Problem::Program(said(&tail.text())))
            }
            Ok(Err(problem)) => Err(problem),
        }
    }

    async fn meet(&mut self) -> Result<(), Problem> {
        let asked = timeout(SILENT, self.ask("server/discover", json!({}), FIRST)).await;
        // One that only knows the handshake can also say nothing at all.
        let next = asked.map_or(Ok(Next::Older), what_next)?;
        match next {
            Next::Modern(about) => self.about = about,
            Next::Older => {
                self.modern = false;
                let result = self.ask("initialize", hello(), FIRST).await?;
                self.about = read_hello(&result)?.1;
                let ready = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
                let sent = self.input.send(ready).await;
                sent.map_err(|_| Problem::Unreachable)?;
            }
        }
        Ok(())
    }

    pub fn about(&self) -> &About {
        &self.about
    }

    /// It has ended, or is about to.
    pub fn is_over(&self) -> bool {
        lock(&self.calls).is_none()
    }

    /// `Unreachable` means that the program surely didn't get it.
    pub async fn ask(
        &self,
        method: &str,
        mut params: Value,
        time: Duration,
    ) -> Result<Value, Fail> {
        if self.modern {
            params["_meta"] = meta();
        }
        let id = self.last_id.fetch_add(1, Ordering::Relaxed) + 1;
        let (reply, answer) = oneshot::channel();
        match &mut *lock(&self.calls) {
            Some(calls) => calls.insert(id, reply),
            None => return Err(Problem::Unreachable.into()),
        };
        // Also when the caller stops waiting.
        let waits = Waits {
            running: self,
            id,
            done: false,
        };
        let message = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        let sent = self.input.send(message).await;
        sent.map_err(|_| Problem::Unreachable)?;
        let answer = timeout(time, answer).await;
        match answer {
            Ok(Ok(message)) => {
                waits.done();
                result(message)
            }
            _ => Err(Problem::Unsure.into()),
        }
    }
}

/// A call that waits for its answer.
struct Waits<'a> {
    running: &'a Running,
    id: u64,
    done: bool,
}

impl Waits<'_> {
    fn done(mut self) {
        self.done = true;
    }
}

impl Drop for Waits<'_> {
    fn drop(&mut self) {
        *lock(&self.running.used) = Instant::now();
        if self.done {
            return;
        }
        let waited = match &mut *lock(&self.running.calls) {
            Some(calls) => calls.remove(&self.id).is_some(),
            None => false,
        };
        // The handshake can't be taken back.
        if waited && self.id > 2 {
            let params = json!({ "requestId": self.id });
            let _ = self.running.input.try_send(
                json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": params }),
            );
        }
    }
}

/// Carries the messages until the program ends, or has had nothing to do for long enough.
async fn serve(
    mut process: Process,
    mut waiting: tokio::sync::mpsc::Receiver<Value>,
    calls: Calls,
    used: Arc<Mutex<Instant>>,
    end: CancellationToken,
) {
    loop {
        let idle = *lock(&used) + IDLE;
        tokio::select! {
            () = end.cancelled() => break,
            message = waiting.recv() => {
                let Some(message) = message else { break };
                if process.send(&message).is_err() {
                    break;
                }
            }
            line = process.next_line() => {
                let Ok(line) = line else { break };
                // Programs also print lines that are no messages.
                if !is_small(&line) {
                    continue;
                }
                let Ok(message) = serde_json::from_slice::<Value>(&line) else {
                    continue;
                };
                if let Some(answer) = taken(&calls, message)
                    && process.send(&answer).is_err()
                {
                    break;
                }
            }
            () = sleep_until(idle) => {
                let mut calls = lock(&calls);
                let busy = calls.as_ref().is_some_and(|calls| !calls.is_empty());
                if busy {
                    *lock(&used) = Instant::now();
                } else if lock(&used).elapsed() >= IDLE {
                    *calls = None;
                    break;
                }
            }
        }
    }
    // Everybody who waits hears that there is no answer.
    *lock(&calls) = None;
    process.end().await;
}

/// At most so many bytes of the end.
fn last_part(text: &str, max: usize) -> &str {
    let mut start = text.len().saturating_sub(max);
    while !text.is_char_boundary(start) {
        start += 1;
    }
    &text[start..]
}

/// Gives an answer to who waits for it. A question of the program gets one here.
fn taken(calls: &Calls, message: Value) -> Option<Value> {
    if let Some(method) = message["method"].as_str() {
        let id = message.get("id").filter(|id| !id.is_null())?;
        return Some(if method == "ping" {
            json!({ "jsonrpc": "2.0", "id": id, "result": {} })
        } else {
            let error = json!({ "code": -32_601, "message": "ADE does not support this" });
            json!({ "jsonrpc": "2.0", "id": id, "error": error })
        });
    }
    let id = message["id"].as_u64()?;
    let waits = lock(calls).as_mut().and_then(|calls| calls.remove(&id));
    if let Some(waits) = waits {
        let _ = waits.send(message);
    }
    None
}
