//! The port for requests that start a schedule. `docs/schedules.md` is the contract.
//!
//! It has one address and nothing else. Every program of this computer can reach it, and a tunnel of
//! the user can lead to it from anywhere. So nothing counts without the key.

use std::collections::{BTreeMap, VecDeque};
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use axum::body::Body;
use axum::extract::{Path as Named, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router, routing};
use futures_util::StreamExt;
use hmac::{Hmac, KeyInit, Mac};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::net::TcpListener;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use super::events::{self, Taken};
use super::when::When;
use super::{Failure, Schedule, gone, read_one, write};
use crate::agents::lock;
use crate::codehosts::{Event, Parts};
use crate::secret::Secret;
use crate::variables::{key_for_sealing, read_key, seal_text, unseal};
use crate::{App, hex, lines, log, random_hex, unhex};

const MAX_BODY: usize = 1024 * 1024;
const MINUTE: Duration = Duration::from_secs(60);
const MOST_A_MINUTE: usize = 60;
/// With new lines and spaces, a text is easier to read, but it can need much more room.
const MAX_PRETTY: usize = 256 * 1024;
/// Another program can go away again.
const AGAIN: Duration = Duration::from_secs(30);
/// Below the ports that the system gives to others.
const PORTS: std::ops::Range<u16> = 20_000..30_000;

#[derive(Default)]
pub struct Door {
    /// The port, when it is open.
    port: Mutex<Option<u16>>,
    problem: Mutex<Option<String>>,
    /// Something changed about the schedules.
    pub soon: Notify,
    /// When the last requests with the key came, and those without it. Who has no key must not use up
    /// the minute of the others.
    asked: Mutex<VecDeque<Instant>>,
    wrong: Mutex<VecDeque<Instant>>,
}

impl Door {
    pub fn port(&self) -> Option<u16> {
        *lock(&self.port)
    }

    pub fn problem(&self) -> Option<String> {
        lock(&self.problem).clone()
    }

    pub fn address(&self, id: &str) -> Option<String> {
        let port = self.port()?;
        Some(format!("http://127.0.0.1:{port}/events/{id}"))
    }
}

/// Whether one more is too many.
fn is_busy(asked: &Mutex<VecDeque<Instant>>) -> bool {
    let mut asked = lock(asked);
    while asked.front().is_some_and(|at| at.elapsed() > MINUTE) {
        asked.pop_front();
    }
    if asked.len() >= MOST_A_MINUTE {
        return true;
    }
    asked.push_back(Instant::now());
    false
}

/// Is open as long as a schedule needs it.
pub async fn run(app: Arc<App>) {
    let door = &app.schedules.door;
    let mut open: Option<CancellationToken> = None;
    loop {
        let result = step(&app, &mut open).await;
        let problem = result.err().map(|error| {
            log(format_args!("no request can start a schedule: {error:#}"));
            format!("{error}")
        });
        let has_problem = problem.is_some();
        let before = std::mem::replace(&mut *lock(&door.problem), problem.clone());
        if before != problem {
            app.shared.changed();
        }
        let wait = async {
            match has_problem {
                true => tokio::time::sleep(AGAIN).await,
                false => std::future::pending().await,
            }
        };
        tokio::select! {
            () = app.stop.cancelled() => return,
            () = door.soon.notified() => {}
            () = wait => {}
        }
    }
}

async fn step(app: &Arc<App>, open: &mut Option<CancellationToken>) -> Result<()> {
    let wanted = app.store.read(|conn| {
        let sql = "SELECT 1 FROM schedules WHERE body ->> '$.when.kind' = 'request' LIMIT 1";
        Ok(conn.prepare(sql)?.exists([])?)
    });
    let wanted = wanted.await?;
    let door = &app.schedules.door;
    if !wanted {
        if let Some(open) = open.take() {
            open.cancel();
            *lock(&door.port) = None;
        }
        return Ok(());
    }
    if open.is_some() {
        return Ok(());
    }
    let listener = listen(app).await?;
    let stop = app.stop.child_token();
    *lock(&door.port) = Some(listener.local_addr()?.port());
    let router = Router::new()
        .route("/events/{id}", routing::post(receive))
        .with_state(Arc::clone(app));
    app.tasks.spawn(lines::serve(
        listener,
        router,
        app.tasks.clone(),
        stop.clone(),
    ));
    *open = Some(stop);
    app.shared.changed();
    Ok(())
}

/// On the port of before, because others have its address.
async fn listen(app: &App) -> Result<TcpListener> {
    let read = app.store.read(|conn| {
        let sql = "SELECT port FROM schedule_port LIMIT 1";
        Ok(conn.query_row(sql, [], |row| row.get(0)).optional()?)
    });
    let before: Option<u16> = read.await?;
    if let Some(port) = before {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await;
        return listener.with_context(|| {
            format!("Another program uses port {port}, so no request can come in")
        });
    }
    for _ in 0..20 {
        let mut random = [0; 2];
        getrandom::fill(&mut random).map_err(|_| anyhow::anyhow!("no random numbers"))?;
        let size = PORTS.end - PORTS.start;
        let port = PORTS.start + u16::from_le_bytes(random) % size;
        let Ok(listener) = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await else {
            continue;
        };
        write(app, move |conn| {
            Ok(conn.execute("INSERT INTO schedule_port (port) VALUES (?1)", [port])?)
        })
        .await?;
        return Ok(listener);
    }
    anyhow::bail!("ADE found no free port for requests")
}

// ---- The key ----

fn label(id: &str) -> String {
    format!("the key for events of the schedule {id}\n")
}

/// Makes a new one. The old one stops at once.
pub async fn new_key(
    State(app): State<Arc<App>>,
    Named(id): Named<String>,
) -> Result<Json<Value>, Failure> {
    let (keys, of) = (keys(&app.data), id.clone());
    let made = tokio::task::spawn_blocking(move || -> Result<_> {
        let key = Zeroizing::new(random_hex::<32>()?);
        let text = Zeroizing::new(format!("{}{}", label(&of), *key));
        let sealed = seal_text(&[key_for_sealing(&keys)?.to_public()], text.as_bytes())?;
        Ok((key, sealed))
    });
    let (key, sealed) = made.await.context("making a key")??;
    let of = id.clone();
    let saved = write(&app, move |conn| {
        let schedule = read_one(conn, &of)?;
        if !schedule.is_some_and(|schedule| schedule.when == When::Request) {
            return Ok(false);
        }
        conn.execute(
            "INSERT INTO schedule_sources (schedule, sealed) VALUES (?1, ?2)
             ON CONFLICT (schedule) DO UPDATE SET sealed = excluded.sealed",
            params![of, sealed],
        )?;
        Ok(true)
    });
    if !saved.await? {
        return Err(gone());
    }
    app.shared.changed();
    let address = app.schedules.door.address(&id);
    Ok(Json(json!({ "address": address, "key": *key })))
}

fn keys(data: &Path) -> PathBuf {
    data.join("keys")
}

fn sealed_key(conn: &Connection, id: &str) -> Result<Option<Vec<u8>>> {
    let sql = "SELECT sealed FROM schedule_sources WHERE schedule = ?1";
    let sealed: Option<Option<Vec<u8>>> = conn.query_row(sql, [id], |row| row.get(0)).optional()?;
    Ok(sealed.flatten())
}

fn open_key(sealed: &[u8], keys: &Path, id: &str) -> Option<Secret> {
    let text = unseal(sealed, &read_key(keys)?)?;
    let text = std::str::from_utf8(&text).ok()?;
    let key = text.strip_prefix(&label(id))?;
    Some(Secret::new(key.to_owned()))
}

/// How the sender showed that it has the key.
enum Shown {
    /// The whole text is signed.
    Signed,
    Plain,
}

/// An error is for the sender and the history.
fn check(headers: &HeaderMap, body: &[u8], key: Option<&Secret>) -> Result<Shown, &'static str> {
    let Some(key) = key else {
        return Err("This schedule has no key yet");
    };
    let text = |name: &str| headers.get(name).map(|value| value.to_str().unwrap_or(""));
    if let Some(signature) = text("x-hub-signature-256") {
        let given: Option<[u8; 32]> = signature.strip_prefix("sha256=").and_then(unhex);
        let mac = Hmac::<Sha256>::new_from_slice(key.reveal().as_bytes());
        let (Some(given), Ok(mut mac)) = (given, mac) else {
            return Err("Its signature was wrong");
        };
        mac.update(body);
        return match mac.verify_slice(&given) {
            Ok(()) => Ok(Shown::Signed),
            Err(_) => Err("Its signature was wrong"),
        };
    }
    let bearer = text("authorization").and_then(|value| value.strip_prefix("Bearer "));
    let Some(given) = bearer.or_else(|| text("x-gitlab-token")) else {
        return Err("It had no key");
    };
    match key.is_same(&Secret::new(given.trim().to_owned())) {
        true => Ok(Shown::Plain),
        false => Err("Its key was wrong"),
    }
}

// ---- A request ----

fn answer(status: StatusCode, error: &str) -> Response {
    (status, Json(json!({ "error": error }))).into_response()
}

async fn receive(
    State(app): State<Arc<App>>,
    Named(id): Named<String>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    // No web page has anything to do here.
    if headers.contains_key(header::ORIGIN) {
        return answer(StatusCode::FORBIDDEN, "no web page can use this");
    }
    match take(&app, id, &headers, body).await {
        Ok(answer) => answer,
        Err(error) => {
            log(format_args!(
                "a request for a schedule went wrong: {error:#}"
            ));
            let words = "ADE has a problem of its own";
            answer(StatusCode::INTERNAL_SERVER_ERROR, words)
        }
    }
}

/// None when it is too large, or when it ends too early.
async fn read(body: Body) -> Result<Vec<u8>, StatusCode> {
    let mut parts = body.into_data_stream();
    let mut all = Vec::new();
    while let Some(part) = parts.next().await {
        let part = part.map_err(|_| StatusCode::BAD_REQUEST)?;
        if all.len() + part.len() > MAX_BODY {
            return Err(StatusCode::PAYLOAD_TOO_LARGE);
        }
        all.extend_from_slice(&part);
    }
    Ok(all)
}

async fn take(app: &Arc<App>, id: String, headers: &HeaderMap, body: Body) -> Result<Response> {
    let read_body = match read(body).await {
        Ok(body) => Ok(body),
        Err(StatusCode::PAYLOAD_TOO_LARGE) => Err("It was larger than 1 MiB"),
        Err(status) => return Ok(answer(status, "the request did not arrive completely")),
    };
    // Only now, because the user can change everything while the request is on its way.
    let (of, keys) = (id.clone(), keys(&app.data));
    let known = app.store.read(move |conn| {
        let Some(schedule) = read_one(conn, &of)?.filter(|one| one.when == When::Request) else {
            return Ok(None);
        };
        let sealed = sealed_key(conn, &of)?;
        let key = sealed.as_deref().and_then(|it| open_key(it, &keys, &of));
        Ok(Some((schedule, sealed, key)))
    });
    let door = &app.schedules.door;
    let too_many = || answer(StatusCode::TOO_MANY_REQUESTS, "too many requests");
    let Some((schedule, sealed, key)) = known.await? else {
        return Ok(match is_busy(&door.wrong) {
            true => too_many(),
            false => answer(StatusCode::NOT_FOUND, "no such schedule"),
        });
    };
    let checked = match &read_body {
        Ok(body) => match check(headers, body, key.as_ref()) {
            Ok(shown) => Ok((body, shown)),
            Err(why) => Err((StatusCode::UNAUTHORIZED, why)),
        },
        Err(why) => Err((StatusCode::PAYLOAD_TOO_LARGE, *why)),
    };
    let (body, shown) = match checked {
        Ok(_) if is_busy(&door.asked) => return Ok(too_many()),
        Ok(checked) => checked,
        Err(_) if is_busy(&door.wrong) => return Ok(too_many()),
        Err((status, why)) => return refuse(app, id, status, why).await,
    };
    let what = headers.get("x-github-event").and_then(|v| v.to_str().ok());
    if what == Some("ping") {
        return Ok(Json(json!({ "ok": true })).into_response());
    }
    let (event, others) = match event(&schedule, headers, body, &shown) {
        Ok(event) => event,
        Err(why) => return refuse(app, id, StatusCode::BAD_REQUEST, why).await,
    };
    let now = app.schedules.now();
    let taken = write(app, move |conn| {
        let tx = conn.unchecked_transaction()?;
        let sql = "SELECT paused FROM schedules WHERE id = ?1";
        let paused: Option<Option<String>> =
            tx.query_row(sql, [&id], |row| row.get(0)).optional()?;
        // Everything can have changed since.
        if sealed_key(&tx, &id)? != sealed {
            return Ok(Some(Err((StatusCode::UNAUTHORIZED, "Its key was wrong"))));
        }
        let schedule = read_one(&tx, &id)?.filter(|one| one.when == When::Request);
        let (Some(paused), Some(schedule)) = (paused, schedule) else {
            return Ok(None);
        };
        let taken = if paused.is_some() || schedule.ends.is_some_and(|ends| now >= ends) {
            let why = match paused.as_deref() {
                Some("you" | "failures") => "The schedule was paused",
                _ => "The schedule had ended",
            };
            events::refuse(&tx, &id, None, why, now)?;
            Err((StatusCode::CONFLICT, why))
        } else {
            Ok(events::take(&tx, &id, &schedule, &event, &others, now)?)
        };
        tx.commit()?;
        Ok(Some(taken))
    });
    let taken = taken.await?;
    app.shared.changed();
    Ok(match taken {
        None => answer(StatusCode::NOT_FOUND, "no such schedule"),
        Some(Err((status, why))) => answer(status, why),
        Some(Ok(Taken::Refused(why))) => answer(StatusCode::BAD_REQUEST, &why),
        Some(Ok(Taken::Full)) => answer(
            StatusCode::TOO_MANY_REQUESTS,
            "too many events wait already",
        ),
        Some(Ok(Taken::Again)) => Json(json!({ "ok": true, "again": true })).into_response(),
        Some(Ok(Taken::Waits)) => {
            app.schedules.soon.notify_one();
            (StatusCode::ACCEPTED, Json(json!({ "ok": true }))).into_response()
        }
    })
}

async fn refuse(app: &App, id: String, status: StatusCode, why: &'static str) -> Result<Response> {
    let now = app.schedules.now();
    write(app, move |conn| {
        let tx = conn.unchecked_transaction()?;
        if read_one(&tx, &id)?.is_some() {
            events::refuse(&tx, &id, None, why, now)?;
        }
        Ok(tx.commit()?)
    })
    .await?;
    app.shared.changed();
    Ok(answer(status, why))
}

/// The event and its other names.
fn event(
    schedule: &Schedule,
    headers: &HeaderMap,
    body: &[u8],
    shown: &Shown,
) -> Result<(Event, Vec<String>), &'static str> {
    let text = std::str::from_utf8(body).map_err(|_| "It was not text")?;
    let json: Option<Value> = serde_json::from_str(text).ok();
    let names = events::names(&schedule.setup.text);
    if json.is_none() && !names.is_empty() {
        return Err("It was no JSON, and the task needs a part of it");
    }
    let values: BTreeMap<_, _> = names
        .into_iter()
        .filter_map(|name| Some((name.to_owned(), part(json.as_ref()?, name)?)))
        .collect();
    let given = [
        "x-github-delivery",
        "x-gitlab-event-uuid",
        "idempotency-key",
    ];
    let given = given
        .iter()
        .find_map(|name| headers.get(*name)?.to_str().ok());
    let given = given.filter(|name| (1..=200).contains(&name.len()));
    let mut all: Vec<_> = given.map(|name| format!("id:{name}")).into_iter().collect();
    // Who repeats it can write another name, but not another text.
    if matches!(shown, Shown::Signed) {
        all.push(format!("text:{}", hex(&Sha256::digest(body))));
    }
    let name = all.pop();
    let name = name.unwrap_or_else(|| format!("one:{}", crate::random_id()));
    let pretty = json.as_ref().and_then(pretty);
    let mut parts = Parts::with(
        "A request to this server",
        "A program sent it to start this schedule.".to_owned(),
    );
    let text = pretty.as_deref().unwrap_or(text);
    if !text.trim().is_empty() {
        parts.add(None, "Its text", text);
    }
    let event = Event {
        name,
        about: None,
        values,
        outside: parts.outside(None),
    };
    Ok((event, all))
}

/// A text that gets no longer than it may.
struct Short(Vec<u8>);

impl std::io::Write for Short {
    fn write(&mut self, part: &[u8]) -> std::io::Result<usize> {
        if self.0.len() + part.len() > MAX_PRETTY {
            return Err(std::io::ErrorKind::FileTooLarge.into());
        }
        self.0.extend_from_slice(part);
        Ok(part.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// None when it is too long. Then the text stays as it came.
fn pretty(json: &Value) -> Option<String> {
    let mut text = Short(Vec::new());
    serde_json::to_writer_pretty(&mut text, json).ok()?;
    String::from_utf8(text.0).ok()
}

/// The value at a path such as `pull_request.head.ref`.
fn part(json: &Value, path: &str) -> Option<String> {
    let found = path.split('.').try_fold(json, |at, name| at.get(name))?;
    match found {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(flag) => Some(flag.to_string()),
        _ => None,
    }
}
