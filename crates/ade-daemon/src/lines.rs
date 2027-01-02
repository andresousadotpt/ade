//! The connections of a door that others than the app can reach. Each one has a time limit, and
//! nobody can use up all of them.

use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use axum::Router;
use axum::extract::Extension;
use hyper_util::rt::TokioIo;
use hyper_util::service::TowerToHyperService;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use crate::agents::lock;
use crate::log;

const MAX_CONNECTIONS: usize = 50;
/// How many of them one phone or machine keeps when others need room.
const MAX_OF_ONE: usize = 4;
/// How long a new connection gets to send its first request.
const FIRST_REQUEST: Duration = Duration::from_secs(10);

/// One open connection. Requests find theirs as an extension.
pub struct Line {
    /// Who sent its last request, when that is someone that the door knows.
    known: Mutex<Option<String>>,
    /// When it ends, unless a new request or a WebSocket starts.
    deadline: Mutex<Instant>,
    end: CancellationToken,
    /// Ends what its last known sender may do here.
    right: watch::Sender<CancellationToken>,
}

impl Line {
    pub fn trust(&self, known: Option<&str>) {
        *lock(&self.known) = known.map(str::to_owned);
    }

    /// It closes when this right ends, also in the middle of a request.
    pub fn end_with(&self, right: CancellationToken) {
        self.right.send_replace(right);
    }

    /// What ends the rights of its last known sender.
    pub fn right(&self) -> CancellationToken {
        self.right.borrow().clone()
    }

    /// Someone else needs its place. A WebSocket has to look at this by itself.
    pub async fn ended(&self) {
        self.end.cancelled().await;
    }

    /// From now on, it may stay open for so long.
    pub fn give(&self, time: Duration) {
        *lock(&self.deadline) = Instant::now() + time;
    }
}

/// The open connections, oldest first. A line is open as long as something holds it.
#[derive(Default)]
struct Lines(Vec<Weak<Line>>);

impl Lines {
    /// Makes room by ending the oldest connection of someone who has too many, or else of a
    /// stranger. Everybody is one until their first answer, so the other way round, one machine
    /// with many connections would keep the others out. None when there is no such one.
    fn add(&mut self) -> Option<Arc<Line>> {
        self.0
            .retain(|line| line.upgrade().is_some_and(|line| !line.end.is_cancelled()));
        if self.0.len() >= MAX_CONNECTIONS {
            let open = self.0.iter().filter_map(Weak::upgrade);
            let open: Vec<_> = open
                .map(|line| {
                    let known = lock(&line.known).clone();
                    (known, line)
                })
                .collect();
            let of = |who: &Option<String>| open.iter().filter(|(known, _)| known == who).count();
            let stranger = open.iter().find(|(known, _)| known.is_none());
            let too_many = open
                .iter()
                .find(|(known, _)| known.is_some() && of(known) > MAX_OF_ONE);
            too_many.or(stranger)?.1.end.cancel();
        }
        let line = Arc::new(Line {
            known: Mutex::default(),
            deadline: Mutex::new(Instant::now() + FIRST_REQUEST),
            end: CancellationToken::new(),
            right: watch::Sender::default(),
        });
        self.0.push(Arc::downgrade(&line));
        Some(line)
    }
}

/// Answers what comes in until the server stops.
pub async fn serve(
    listener: TcpListener,
    router: Router,
    tasks: TaskTracker,
    stop: CancellationToken,
) {
    let mut lines = Lines::default();
    loop {
        let accepted = tokio::select! {
            () = stop.cancelled() => return,
            accepted = listener.accept() => accepted,
        };
        let stream = match accepted {
            Ok((stream, _)) => stream,
            Err(error) => {
                // Usually too many open files. Trying again at once would not help.
                log(format_args!("cannot accept a connection: {error}"));
                tokio::time::sleep(Duration::from_millis(200)).await;
                continue;
            }
        };
        // Without a line, the connection closes here.
        if let Some(line) = lines.add() {
            tasks.spawn(serve_line(stream, router.clone(), line, stop.clone()));
        }
    }
}

async fn serve_line(stream: TcpStream, router: Router, line: Arc<Line>, stop: CancellationToken) {
    // Small messages must not wait for the previous one to be confirmed. Without it, they do.
    let _ = stream.set_nodelay(true);
    let router = router.layer(Extension(Arc::clone(&line)));
    let connection = hyper::server::conn::http1::Builder::new()
        .serve_connection(TokioIo::new(stream), TowerToHyperService::new(router))
        .with_upgrades();
    tokio::pin!(connection);
    let mut rights = line.right.subscribe();
    loop {
        let right = rights.borrow_and_update().clone();
        let deadline = *lock(&line.deadline);
        tokio::select! {
            // The reasons to end come first: a request that lost its right must not go one step
            // further.
            biased;
            () = right.cancelled() => return,
            () = line.end.cancelled() => return,
            () = stop.cancelled() => return,
            // Ends here when it becomes a WebSocket, which has its own limits. An error means
            // that the other side is gone or does not speak HTTP.
            _ = &mut connection => return,
            _ = rights.changed() => {}
            () = tokio::time::sleep_until(deadline) => {
                if *lock(&line.deadline) <= Instant::now() {
                    return;
                }
            }
        }
    }
}
