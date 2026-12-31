//! The load generator of `/bench/load`: text that streams into sessions at a fixed rate.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use tokio::task::JoinHandle;
use tokio::time::MissedTickBehavior;
use tokio_util::sync::CancellationToken;

use crate::content::{self, Rng};
use crate::log;
use crate::model::EventBody;
use crate::store::Store;

const UPDATES_PER_ROW: u32 = 200;

pub struct Load {
    stop: CancellationToken,
    task: JoinHandle<()>,
    sessions: Vec<String>,
}

/// One session's text.
struct Stream {
    session: String,
    rng: Rng,
    pieces: VecDeque<String>,
    row: Option<String>,
    updates: u32,
}

impl Load {
    pub fn start(store: Arc<Store>, sessions: Vec<String>, updates_per_second: u32) -> Self {
        let stop = CancellationToken::new();
        let streams = sessions
            .iter()
            .enumerate()
            .map(|(index, session)| Stream {
                session: session.clone(),
                rng: Rng::new(1_000 + index as u64),
                pieces: VecDeque::new(),
                row: None,
                updates: 0,
            })
            .collect();
        let task = tokio::spawn({
            let stop = stop.clone();
            async move {
                if let Err(error) = run(&store, streams, updates_per_second, &stop).await {
                    log(format_args!("the load stopped: {error:#}"));
                }
            }
        });
        Self {
            stop,
            task,
            sessions,
        }
    }

    /// Stops, and gives the last event number of each session once all of it is saved.
    pub async fn stop(self, store: &Store) -> BTreeMap<String, i64> {
        self.stop.cancel();
        if let Err(error) = self.task.await {
            log(format_args!("the load failed: {error}"));
        }
        let state = store.sessions();
        let state = state.borrow();
        self.sessions
            .into_iter()
            .filter_map(|id| state.get(&id).map(|e| (id, e.session.last_seq)))
            .collect()
    }
}

async fn run(
    store: &Store,
    mut streams: Vec<Stream>,
    rate: u32,
    stop: &CancellationToken,
) -> Result<()> {
    let every = Duration::from_secs_f64(1.0 / f64::from(rate)).max(Duration::from_millis(1));
    let mut timer = tokio::time::interval(every);
    timer.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let start = Instant::now();
    let mut made: u64 = 0;
    let mut turn = 0;
    loop {
        tokio::select! {
            () = stop.cancelled() => break,
            _ = timer.tick() => {}
        }
        // Counted from the clock, so that late timers do not lower the rate. After a long pause,
        // such as sleep, at most a tenth of a second is made up.
        let wanted = (start.elapsed().as_secs_f64() * f64::from(rate)) as u64;
        made = made.max(wanted.saturating_sub(u64::from(rate / 10 + 1)));
        let mut events: Vec<Vec<EventBody>> = streams.iter().map(|_| Vec::new()).collect();
        while made < wanted {
            streams[turn].update(&mut events[turn])?;
            turn = (turn + 1) % streams.len();
            made += 1;
        }
        save(store, &streams, events).await?;
    }
    let mut events: Vec<Vec<EventBody>> = Vec::new();
    for stream in &mut streams {
        let ended = stream
            .row
            .take()
            .map(|row_id| EventBody::TextEnd { row_id });
        events.push(ended.into_iter().collect());
    }
    save(store, &streams, events).await
}

/// Waits until the events are saved, so that the load can never run ahead of the disk.
async fn save(store: &Store, streams: &[Stream], events: Vec<Vec<EventBody>>) -> Result<()> {
    let mut answers = Vec::new();
    for (stream, bodies) in streams.iter().zip(events) {
        if !bodies.is_empty() {
            answers.push(store.append(&stream.session, bodies)?);
        }
    }
    for answer in answers {
        answer.await?.map_err(|error| anyhow!(error))?;
    }
    Ok(())
}

impl Stream {
    fn update(&mut self, events: &mut Vec<EventBody>) -> Result<()> {
        let row_id = match &self.row {
            Some(row_id) => row_id.clone(),
            None => {
                let row_id = format!("load-{}", crate::random_hex::<8>()?);
                events.push(EventBody::TextStart {
                    row_id: row_id.clone(),
                });
                self.updates = 0;
                self.row = Some(row_id.clone());
                row_id
            }
        };
        if self.pieces.is_empty() {
            let text = content::long_reply(&mut self.rng);
            self.pieces = content::pieces(&mut self.rng, &text, 4, 24).into();
        }
        let text = self.pieces.pop_front().unwrap_or_default();
        events.push(EventBody::TextDelta {
            row_id: row_id.clone(),
            text,
        });
        self.updates += 1;
        if self.updates == UPDATES_PER_ROW {
            events.push(EventBody::TextEnd { row_id });
            self.row = None;
            // The next row starts with a new reply.
            self.pieces.clear();
        }
        Ok(())
    }
}
