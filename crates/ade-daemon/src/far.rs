//! The way of a phone to the other servers of the group. `docs/phone.md` is the contract.
//!
//! This server has the pass, and never gives it or an address to the phone. Only what is in the
//! lists here goes through, and each message is read on its way.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use axum::Extension;
use axum::body::Body;
use axum::extract::rejection::JsonRejection;
use axum::extract::ws::{CloseFrame, Message, WebSocket, close_code};
use axum::extract::{FromRequest, Path, Query, Request, State, WebSocketUpgrade};
use axum::http::header::{AUTHORIZATION, CACHE_CONTROL, CONTENT_TYPE, HOST};
use axum::http::{HeaderValue, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::{Json, http};
use futures_util::{SinkExt, StreamExt};
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::{Bytes, Incoming};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio::time::{Instant, timeout};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{self, Message as FarMessage};

use crate::agents::lock;
use crate::http::{
    BringIn, Failure, MAX_MESSAGE, NewChosen, NewSession, Settle, read_private_up_to, refuse,
};
use crate::lines::Line;
use crate::phones::{Closing, Connection, Known, Presence};
use crate::setups;
use crate::shared::link::{Way, parse_address};
use crate::snooze::Snooze;
use crate::store::now_ms;
use crate::ws::{self, FromPhone, REMOVED};
use crate::{App, images, outgoing};

/// How long another server gets to connect, and to answer a small question.
const PATIENCE: Duration = Duration::from_secs(10);
/// How long it gets for anything else. The connection of the phone has limits of its own.
const LONG: Duration = Duration::from_secs(5 * 60);
/// A pass that ends sooner is not used any more.
const NEARLY_OVER_MS: i64 = 60 * 1000;
/// A pass that is younger is good enough for a phone that asks for a new one. The other server keeps
/// only some for this one, and the app on the computer needs one too.
const FRESH: Duration = Duration::from_secs(10);
/// What is asked for the checks here.
const MAX_SMALL: usize = 1024 * 1024;
/// One message of another server. They are far smaller.
const MAX_FAR_MESSAGE: usize = 16 * 1024 * 1024;
const TICK: Duration = Duration::from_secs(10);
const MAX_SILENCE: Duration = Duration::from_secs(25);
const GOODBYE_TIME: Duration = Duration::from_millis(500);
pub const NO_PROJECT: &str = "A phone can start a session only in a project that has one";
const SILENT: &str = "It does not answer";

type Slot = Arc<tokio::sync::Mutex<Option<Got>>>;

struct Got {
    way: Arc<Way>,
    at: Instant,
}

/// The passes that this server got for its phones and its notifications.
#[derive(Default)]
pub struct Far(Mutex<HashMap<String, Slot>>);

impl Far {
    /// The way in to a server. `stale` is a pass that did not work, or nothing. `Some("")` asks for
    /// another one, if this one is not new.
    async fn way(
        &self,
        app: &App,
        machine: &str,
        stale: Option<&str>,
    ) -> Result<Arc<Way>, Failure> {
        if !app.shared.has(machine).await? {
            lock(&self.0).remove(machine);
            return Err(gone());
        }
        let slot = Arc::clone(lock(&self.0).entry(machine.to_owned()).or_default());
        // One question at a time for each server.
        let mut slot = slot.lock().await;
        if let Some(Got { way, at }) = &*slot
            && way.expires_at > now_ms() + NEARLY_OVER_MS
            && stale.is_none_or(|stale| match stale {
                "" => at.elapsed() < FRESH,
                stale => stale != way.pass,
            })
        {
            return Ok(Arc::clone(way));
        }
        *slot = None;
        let way = Arc::new(app.shared.ask_for_pass(machine).await?);
        *slot = Some(Got {
            way: Arc::clone(&way),
            at: Instant::now(),
        });
        Ok(way)
    }
}

fn gone() -> Failure {
    let text = "This server is not in the group any more";
    Failure(StatusCode::NOT_FOUND, text.to_owned())
}

fn silent() -> Failure {
    Failure(StatusCode::BAD_GATEWAY, SILENT.to_owned())
}

// ---- Requests ----

/// What goes through, and what this server has to do with it.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Read,
    Image,
    Upload,
    Folder,
    Start,
    /// A new session with more choices.
    Chosen,
    Bring,
    /// A setup, which the other server looks at.
    Setup,
    AskAgain,
    /// A finished session needs nothing more, or does again.
    Settle,
    /// A session is out of the way until a time.
    Snooze,
}

/// The same requests as at the door for phones. `path` is without the first `/`.
fn kind_of(method: &Method, path: &str) -> Option<Kind> {
    let parts: Vec<_> = path.split('/').collect();
    let is_plain = |part: &&str| {
        let fits = |b: u8| b.is_ascii_alphanumeric() || b"-_.~".contains(&b);
        !part.is_empty() && *part != "." && *part != ".." && part.bytes().all(fits)
    };
    if !parts.iter().all(is_plain) {
        return None;
    }
    match (method, &*parts) {
        (&Method::GET, ["agents" | "sessions" | "projects"] | ["copies", "space"]) => {
            Some(Kind::Read)
        }
        (&Method::GET, ["agents", _, "options"]) => Some(Kind::Read),
        (
            &Method::GET,
            [
                "sessions",
                _,
                "rows" | "turns" | "images" | "find" | "commands" | "helpers" | "changes",
            ],
        ) => Some(Kind::Read),
        (&Method::GET, ["sessions", _, "rows", _, "output"]) => Some(Kind::Read),
        (&Method::GET, ["images", _]) => Some(Kind::Image),
        (&Method::GET, ["folder"]) => Some(Kind::Folder),
        (&Method::POST, ["images"]) => Some(Kind::Upload),
        (&Method::POST, ["sessions"]) => Some(Kind::Start),
        (&Method::POST, ["sessions", "setup"]) => Some(Kind::Chosen),
        (&Method::POST, ["sessions", _, "bring-in"]) => Some(Kind::Bring),
        (&Method::POST, ["sessions", _, "ask-again"]) => Some(Kind::AskAgain),
        (&Method::POST, ["sessions", _, "settle"]) => Some(Kind::Settle),
        (&Method::POST, ["sessions", _, "snooze"]) => Some(Kind::Snooze),
        (&Method::POST, ["setups", "check"]) => Some(Kind::Setup),
        _ => None,
    }
}

#[derive(Deserialize)]
pub struct Again {
    #[serde(default)]
    again: bool,
}

/// Whether the app may use this server now. `again` after the last pass did not work.
pub async fn open(
    State(app): State<Arc<App>>,
    Path(machine): Path<String>,
    Query(Again { again }): Query<Again>,
) -> Result<Json<Value>, Failure> {
    app.far.way(&app, &machine, again.then_some("")).await?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn ask(
    State(app): State<Arc<App>>,
    Extension(line): Extension<Arc<Line>>,
    request: Request,
) -> Result<Response, Failure> {
    let uri = request.uri().clone();
    let asked = uri.path().strip_prefix("/far/");
    let (machine, path) = asked
        .and_then(|rest| rest.split_once('/'))
        .ok_or_else(gone)?;
    let Some(kind) = kind_of(request.method(), path) else {
        return Ok(refuse(StatusCode::NOT_FOUND, "not found"));
    };
    let mut question = Question {
        app: &app,
        machine,
        method: request.method().clone(),
        target: match uri.query() {
            Some(query) => format!("/{path}?{query}"),
            None => format!("/{path}"),
        },
        body: Bytes::new(),
    };
    match kind {
        Kind::Read | Kind::Image => {}
        Kind::Folder => {
            #[derive(Deserialize)]
            struct Folder {
                path: String,
            }
            let asked = Query::<Folder>::try_from_uri(&uri);
            let Query(Folder { path }) = asked.map_err(|_| no_project())?;
            check_project(&app, machine, &path).await?;
            question.target = folder_target(&path);
        }
        Kind::Upload => {
            line.give(LONG);
            let body = Limited::new(request.into_body(), images::MAX_BYTES).collect();
            let body = body.await.map_err(|_| {
                let text = "this image is larger than 10 MB, or did not arrive completely";
                Failure(StatusCode::BAD_REQUEST, text.to_owned())
            })?;
            question.body = body.to_bytes();
        }
        Kind::Bring => {
            line.give(LONG);
            let read = Json::<BringIn>::from_request(request, &()).await;
            let bad = |error: JsonRejection| Failure(StatusCode::BAD_REQUEST, error.body_text());
            let Json(wanted) = read.map_err(bad)?;
            let body = serde_json::to_vec(&wanted).context("what comes in as JSON")?;
            question.body = body.into();
        }
        Kind::AskAgain => {}
        Kind::Settle => {
            let read = Json::<Settle>::from_request(request, &()).await;
            let bad = |error: JsonRejection| Failure(StatusCode::BAD_REQUEST, error.body_text());
            let Json(mut wanted) = read.map_err(bad)?;
            wanted.only_done = true;
            let body = serde_json::to_vec(&wanted).context("what is settled as JSON")?;
            question.body = body.into();
        }
        Kind::Snooze => {
            let read = Json::<Snooze>::from_request(request, &()).await;
            let bad = |error: JsonRejection| Failure(StatusCode::BAD_REQUEST, error.body_text());
            let Json(wanted) = read.map_err(bad)?;
            let body = serde_json::to_vec(&wanted).context("a time as JSON")?;
            question.body = body.into();
        }
        Kind::Setup => {
            let mut wanted: Value =
                read_private_up_to(request.into_body(), setups::MAX_BODY).await?;
            if !wanted.is_object() {
                return Err(refuse_setup());
            }
            wanted["phone"] = true.into();
            question.body = wanted.to_string().into();
        }
        Kind::Chosen => {
            line.give(LONG);
            let read = Json::<NewChosen>::from_request(request, &()).await;
            let bad = |error: JsonRejection| Failure(StatusCode::BAD_REQUEST, error.body_text());
            let Json(mut new) = read.map_err(bad)?;
            check_new(&app, machine, &mut new.session).await?;
            let body = serde_json::to_vec(&new).context("a new session as JSON")?;
            question.body = body.into();
        }
        Kind::Start => {
            line.give(LONG);
            let read = Json::<NewSession>::from_request(request, &()).await;
            let bad = |error: JsonRejection| Failure(StatusCode::BAD_REQUEST, error.body_text());
            let Json(mut new) = read.map_err(bad)?;
            check_new(&app, machine, &mut new).await?;
            let body = serde_json::to_vec(&new).context("a new session as JSON")?;
            question.body = body.into();
        }
    }
    answer(question.send(LONG).await?, kind)
}

/// Only in a project that the other server names, and in a copy when it has Git.
async fn check_new(app: &App, machine: &str, new: &mut NewSession) -> Result<(), Failure> {
    #[derive(Deserialize)]
    struct State {
        git: bool,
    }
    check_project(app, machine, &new.folder).await?;
    let state: State = small(app, machine, folder_target(&new.folder)).await?;
    new.worktree = state.git;
    Ok(())
}

fn refuse_setup() -> Failure {
    Failure(StatusCode::BAD_REQUEST, "this is no setup".to_owned())
}

fn no_project() -> Failure {
    Failure(StatusCode::BAD_REQUEST, NO_PROJECT.to_owned())
}

fn folder_target(path: &str) -> String {
    let mut target = "/folder?path=".to_owned();
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~/".contains(&byte) {
            target.push(char::from(byte));
        } else {
            target.push_str(&format!("%{byte:02X}"));
        }
    }
    target
}

/// The other server says which projects it has.
async fn check_project(app: &App, machine: &str, path: &str) -> Result<(), Failure> {
    #[derive(Deserialize)]
    struct Project {
        path: String,
    }
    #[derive(Deserialize)]
    struct Projects {
        projects: Vec<Project>,
    }
    let known: Projects = small(app, machine, "/projects".to_owned()).await?;
    let known: HashSet<_> = known.projects.into_iter().map(|one| one.path).collect();
    known.contains(path).then_some(()).ok_or_else(no_project)
}

/// Asks for a small answer that this server reads itself.
pub async fn small<T: DeserializeOwned>(
    app: &App,
    machine: &str,
    target: String,
) -> Result<T, Failure> {
    ask_small(app, machine, Method::GET, target, Bytes::new()).await
}

/// Sends something small, once.
pub async fn small_post<T: DeserializeOwned>(
    app: &App,
    machine: &str,
    target: String,
    body: Bytes,
) -> Result<T, Failure> {
    ask_small(app, machine, Method::POST, target, body).await
}

async fn ask_small<T: DeserializeOwned>(
    app: &App,
    machine: &str,
    method: Method,
    target: String,
    body: Bytes,
) -> Result<T, Failure> {
    let question = Question {
        app,
        machine,
        method,
        target,
        body,
    };
    let asked = async {
        let answer = question.send(PATIENCE).await?;
        let status = answer.status();
        let body = Limited::new(answer.into_body(), MAX_SMALL).collect().await;
        let body = body.map_err(|_| silent())?.to_bytes();
        if status == StatusCode::OK {
            return serde_json::from_slice(&body).map_err(|_| other_version());
        }
        #[derive(Deserialize)]
        struct Said {
            error: String,
        }
        Err(match serde_json::from_slice::<Said>(&body) {
            Ok(said) if status.is_client_error() => Failure(status, said.error),
            _ => other_version(),
        })
    };
    timeout(PATIENCE * 2, asked).await.map_err(|_| silent())?
}

fn other_version() -> Failure {
    let text = "ADE cannot read its answer. It may have another version";
    Failure(StatusCode::BAD_GATEWAY, text.to_owned())
}

struct Question<'a> {
    app: &'a App,
    machine: &'a str,
    method: Method,
    target: String,
    body: Bytes,
}

impl Question<'_> {
    /// Asks once more with a new pass when the first one did not work: it can be over, and the
    /// server can have another address.
    async fn send(&self, time: Duration) -> Result<http::Response<Incoming>, Failure> {
        let mut way = self.app.far.way(self.app, self.machine, None).await?;
        let mut answer = self.with(&way, time).await;
        if !matches!(&answer, Ok(one) if one.status() != StatusCode::UNAUTHORIZED) {
            way = self
                .app
                .far
                .way(self.app, self.machine, Some(&way.pass))
                .await?;
            // What starts something must not start twice. It was not let in, or never got there.
            let is_over = answer
                .as_ref()
                .is_ok_and(|one| one.status() == StatusCode::UNAUTHORIZED);
            if is_over || self.method == Method::GET {
                answer = self.with(&way, time).await;
            }
        }
        let answer = answer.map_err(|_| silent())?;
        match answer.status() {
            StatusCode::UNAUTHORIZED => {
                let text = "This server does not let the app on this computer in";
                Err(Failure(StatusCode::FORBIDDEN, text.to_owned()))
            }
            status if status.is_success() || status.as_u16() >= 400 => Ok(answer),
            // It never sends anyone to another address.
            _ => Err(other_version()),
        }
    }

    async fn with(&self, way: &Way, time: Duration) -> Result<http::Response<Incoming>> {
        let stream = connect(&way.address).await?;
        let (name, port) = parse_address(&way.address).context("a wrong address")?;
        let mut request = http::Request::builder()
            .method(self.method.clone())
            .uri(self.target.parse::<Uri>()?)
            .header(HOST, format!("{name}:{port}"))
            .header(AUTHORIZATION, bearer(&way.pass)?);
        if self.method == Method::POST {
            request = request.header(CONTENT_TYPE, "application/json");
        }
        let request = request.body(Full::new(self.body.clone()))?;
        timeout(time, outgoing::send(stream, request)).await?
    }
}

fn bearer(pass: &str) -> Result<HeaderValue> {
    let mut value = HeaderValue::from_str(&format!("Bearer {pass}"))?;
    value.set_sensitive(true);
    Ok(value)
}

async fn connect(address: &str) -> Result<TcpStream> {
    let (name, port) = parse_address(address).context("a wrong address")?;
    let stream = timeout(PATIENCE, TcpStream::connect((name, port))).await??;
    let _ = stream.set_nodelay(true);
    Ok(stream)
}

/// Gives the answer to the phone. In the browser it comes from this server, so nothing of another
/// one may be a page or a script.
fn answer(given: http::Response<Incoming>, kind: Kind) -> Result<Response, Failure> {
    const IMAGES: [&str; 4] = ["image/png", "image/jpeg", "image/gif", "image/webp"];
    let (head, body) = given.into_parts();
    let is_image = kind == Kind::Image && head.status == StatusCode::OK;
    let content_type = if is_image {
        let said = head.headers.get(CONTENT_TYPE);
        let known = IMAGES
            .into_iter()
            .find(|one| said.is_some_and(|said| said == one));
        known.ok_or_else(other_version)?
    } else {
        "application/json"
    };
    let mut response =
        (head.status, [(CONTENT_TYPE, content_type)], Body::new(body)).into_response();
    if is_image {
        let keep = HeaderValue::from_static("private, max-age=31536000, immutable");
        response.headers_mut().insert(CACHE_CONTROL, keep);
    }
    Ok(response)
}

// ---- WebSockets ----

pub type FarSocket = WebSocketStream<TcpStream>;

/// Opens a WebSocket to another server, and says hello.
pub async fn join(app: &App, machine: &str) -> Result<FarSocket, Failure> {
    let way = app.far.way(app, machine, None).await?;
    let open = async {
        let stream = connect(&way.address).await?;
        let Some(place) = way.address.strip_prefix("http://") else {
            bail!("a wrong address");
        };
        let config = WebSocketConfig::default()
            .max_message_size(Some(MAX_FAR_MESSAGE))
            .max_frame_size(Some(MAX_FAR_MESSAGE));
        let address = format!("ws://{place}/ws");
        let (mut socket, _) =
            tokio_tungstenite::client_async_with_config(address, stream, Some(config)).await?;
        let hello = json!({ "type": "hello", "token": way.pass }).to_string();
        socket.send(FarMessage::text(hello)).await?;
        anyhow::Ok(socket)
    };
    timeout(PATIENCE, open)
        .await
        .ok()
        .and_then(Result::ok)
        .ok_or_else(silent)
}

/// Whether the other server said that this one may not come in any more.
pub fn is_over(message: &FarMessage) -> bool {
    let FarMessage::Close(Some(frame)) = message else {
        return false;
    };
    [REMOVED, close_code::POLICY].contains(&u16::from(frame.code))
}

pub async fn web_socket(
    State(app): State<Arc<App>>,
    Path(machine): Path<String>,
    Extension(phone): Extension<Known>,
    Extension(line): Extension<Arc<Line>>,
    upgrade: WebSocketUpgrade,
) -> Result<Response, Failure> {
    if !app.shared.has(&machine).await? {
        return Err(gone());
    }
    let Some(connection) = app.phones.connect(&phone.id, Some(&machine)) else {
        let text = "this phone is not connected";
        return Ok(refuse(StatusCode::UNAUTHORIZED, text));
    };
    Ok(upgrade
        .max_message_size(MAX_MESSAGE)
        .max_frame_size(MAX_MESSAGE)
        .on_upgrade(move |socket| {
            let tasks = app.tasks.clone();
            tasks.track_future(async move {
                tokio::select! {
                    biased;
                    () = line.ended() => {}
                    () = carry(socket, &app, &machine, connection) => {}
                }
                // Counts as an open connection until here.
                drop(line);
            })
        }))
}

/// Why it closes, when the phone is still there to hear it.
type End = Option<(u16, &'static str)>;
const AGAIN: End = Some((close_code::AGAIN, "the other server is not connected"));
const NOT_LET_IN: End = Some((REMOVED, "this server does not let the app in"));

async fn carry(mut phone: WebSocket, app: &App, machine: &str, connection: Connection) {
    let Connection { presence, closing } = connection;
    let cut = app.cut_signal();
    let end = tokio::select! {
        biased;
        () = cut.cancelled() => None,
        closing = closing => Some(match closing.unwrap_or(Closing::Removed) {
            Closing::Removed => (REMOVED, "this phone was removed"),
            Closing::Replaced => (close_code::AGAIN, "this phone opened too many connections"),
        }),
        end = pass_on(&mut phone, app, machine, &presence) => end,
    };
    let Some((code, reason)) = end else {
        return;
    };
    let goodbye = async {
        let frame = CloseFrame {
            code,
            reason: reason.into(),
        };
        if phone.send(Message::Close(Some(frame))).await.is_ok() {
            while let Some(Ok(_)) = phone.recv().await {}
        }
    };
    let _ = timeout(GOODBYE_TIME, goodbye).await;
}

/// Passes messages on, both ways, until one side ends.
async fn pass_on(phone: &mut WebSocket, app: &App, machine: &str, presence: &Presence) -> End {
    let first = timeout(PATIENCE / 2, phone.recv()).await;
    let Ok(Some(Ok(Message::Text(text)))) = first else {
        return None;
    };
    if !matches!(ws::read_from_phone(&text), Ok(FromPhone::Hello)) {
        return Some((close_code::POLICY, "the first message must be hello"));
    }
    let mut shared = app.shared.changes();
    let mut far = match join(app, machine).await {
        Ok(far) => far,
        Err(Failure(StatusCode::FORBIDDEN | StatusCode::NOT_FOUND, _)) => return NOT_LET_IN,
        Err(_) => return AGAIN,
    };
    let (mut heard_phone, mut heard_far) = (Instant::now(), Instant::now());
    let mut tick = tokio::time::interval(TICK);
    loop {
        tokio::select! {
            said = phone.recv() => {
                let Some(Ok(said)) = said else {
                    return None;
                };
                heard_phone = Instant::now();
                let Message::Text(text) = said else {
                    continue;
                };
                match ws::read_from_phone(&text) {
                    Ok(FromPhone::Other(text)) => {
                        if !to_far(&mut far, FarMessage::text(text)).await {
                            return AGAIN;
                        }
                    }
                    // The phone says to its own server whether someone looks.
                    Ok(FromPhone::Hello | FromPhone::Watching) => {}
                    Err(problem) => {
                        if !to_phone(phone, Message::Text(problem.into())).await {
                            return None;
                        }
                    }
                }
            }
            said = far.next() => {
                let Some(Ok(said)) = said else {
                    return AGAIN;
                };
                heard_far = Instant::now();
                if is_over(&said) {
                    return NOT_LET_IN;
                }
                if let FarMessage::Text(text) = said
                    && ws::is_for_phones(&text)
                    && !to_phone(phone, Message::Text(text.as_str().into())).await
                {
                    return None;
                }
            }
            _ = shared.changed() => {
                if !app.shared.has(machine).await.unwrap_or(false) {
                    return NOT_LET_IN;
                }
            }
            _ = tick.tick() => {
                if heard_phone.elapsed() > MAX_SILENCE {
                    return None;
                }
                if heard_far.elapsed() > MAX_SILENCE {
                    return AGAIN;
                }
                presence.seen();
                // Browsers answer by themselves. The other server asks for the same.
                if !to_phone(phone, Message::Ping(Bytes::new())).await {
                    return None;
                }
            }
        }
    }
}

/// False when it is gone, or takes nothing any more.
async fn to_phone(phone: &mut WebSocket, message: Message) -> bool {
    matches!(timeout(MAX_SILENCE, phone.send(message)).await, Ok(Ok(())))
}

async fn to_far(far: &mut FarSocket, message: FarMessage) -> bool {
    let sent: Result<Result<(), tungstenite::Error>, _> =
        timeout(MAX_SILENCE, far.send(message)).await;
    matches!(sent, Ok(Ok(())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_requests_of_a_phone_should_go_through() {
        let get = |path| kind_of(&Method::GET, path);
        assert_eq!(get("sessions"), Some(Kind::Read));
        assert_eq!(get("sessions/live-1/rows/r-2/output"), Some(Kind::Read));
        assert_eq!(get("copies/space"), Some(Kind::Read));
        assert_eq!(get("sessions/live-1/helpers"), Some(Kind::Read));
        assert_eq!(get("images/a1"), Some(Kind::Image));
        assert_eq!(get("folder"), Some(Kind::Folder));
        assert_eq!(kind_of(&Method::POST, "sessions"), Some(Kind::Start));
        let brings = "sessions/live-1/bring-in";
        assert_eq!(kind_of(&Method::POST, brings), Some(Kind::Bring));
        assert_eq!(get(brings), None);
        let post = |path: &str| kind_of(&Method::POST, path);
        assert_eq!(post("sessions/setup"), Some(Kind::Chosen));
        assert_eq!(post("sessions/live-1/ask-again"), Some(Kind::AskAgain));
        assert_eq!(post("sessions/live-1/settle"), Some(Kind::Settle));
        assert_eq!(get("sessions/live-1/settle"), None);
        assert_eq!(post("sessions/live-1/snooze"), Some(Kind::Snooze));
        assert_eq!(post("setups/check"), Some(Kind::Setup));
        for path in ["setups", "setups/about", "setups/a/remove"] {
            assert_eq!(post(path), None, "{path}");
        }
        for bad in [
            "",
            "variables",
            "shared",
            "phones",
            "about",
            "computer",
            "copies",
            "copies/remove",
            "runs",
            "health",
            "ws",
            "sessions/live-1/files",
            "sessions/live-1/file",
            "sessions/live-1/search",
            "sessions/live-1/options",
            "sessions/../variables",
            "sessions/./rows",
            "sessions//rows",
            "sessions/%2e%2e/rows",
            "sessions/a%2fb/rows",
            "sessions/live-1/rows/",
            "agents/",
            "/agents",
        ] {
            assert_eq!(get(bad), None, "{bad}");
        }
        for bad in [
            "agents",
            "variables",
            "sessions/live-1/helpers",
            "phones/code",
            "copies/remove",
            "copies/space",
            "images/a1",
        ] {
            assert_eq!(kind_of(&Method::POST, bad), None, "{bad}");
        }
        assert_eq!(kind_of(&Method::DELETE, "sessions"), None);
    }

    #[test]
    fn a_folder_should_stay_one_value_in_the_address() {
        assert_eq!(
            folder_target("/work/a b&c=d#é"),
            "/folder?path=/work/a%20b%26c%3Dd%23%C3%A9"
        );
    }
}
