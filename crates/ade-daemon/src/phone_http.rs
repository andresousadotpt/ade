//! The port for phones: its own list of requests, and its own checks. `docs/phone.md` is the
//! contract. Nothing from the desktop's port is here unless the router below names it.

use std::net::Ipv4Addr;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use anyhow::{Result, bail};
use axum::extract::rejection::JsonRejection;
use axum::extract::{DefaultBodyLimit, Extension, Request, State, WebSocketUpgrade};
use axum::http::header::{
    CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_TYPE, COOKIE, HOST, ORIGIN, REFERRER_POLICY,
    SET_COOKIE, X_CONTENT_TYPE_OPTIONS,
};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri};
use axum::middleware::{Next, from_fn_with_state};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use hyper_util::rt::TokioIo;
use hyper_util::service::TowerToHyperService;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use crate::agents::lock;
use crate::http::{
    Failure, MAX_MESSAGE, add_image, agents, find_files, image, output, refuse, rows,
    session_commands, session_images, session_turns, sessions,
};
use crate::phone_files::AppFiles;
use crate::phones::{Known, clean_name};
use crate::{App, log, ws};

const MAX_CONNECTIONS: usize = 50;
/// How long a new connection gets to send its first request.
const FIRST_REQUEST: Duration = Duration::from_secs(10);
/// How long a request may take, with its answer and the pause after it. Not for WebSockets.
const REQUEST: Duration = Duration::from_secs(60);
/// The same for an image, which can take long over a slow connection.
const UPLOAD: Duration = Duration::from_secs(5 * 60);
/// A code and a name need far less.
const MAX_BODY: usize = 4 * 1024;
/// The server forgets a phone much sooner. This is the longest that browsers keep a cookie.
const COOKIE_SECONDS: u32 = 400 * 24 * 60 * 60;
/// The same for every code that does not work, so that it gives no hint.
const WRONG_CODE: &str = "This code is wrong or too old. Make a new one on the computer.";

/// What the port for phones needs to know about itself.
pub struct Door {
    /// The one address that phones use.
    pub origin: String,
    pub port: u16,
    policy: HeaderValue,
    files: AppFiles,
}

impl Door {
    /// Errors do not repeat the origin, because it has the name of the computer.
    pub async fn open(port: u16, origin: &str, files: &Path) -> Result<(Self, TcpListener)> {
        let Some(origin) = parse_origin(origin) else {
            bail!("--phone-origin must be https://<name>, or http://localhost:<port> for tests");
        };
        let socket = origin.replacen("http", "ws", 1);
        let policy = format!(
            "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data: blob:; \
             font-src 'self'; manifest-src 'self'; connect-src 'self' {socket}; \
             base-uri 'none'; form-action 'none'; frame-ancestors 'none'"
        );
        let files = AppFiles::read(files)?;
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await?;
        let door = Self {
            port: listener.local_addr()?.port(),
            policy: HeaderValue::from_str(&policy)?,
            origin,
            files,
        };
        Ok((door, listener))
    }

    fn host(&self) -> &str {
        self.origin.split_once("://").map_or("", |(_, host)| host)
    }

    fn is_https(&self) -> bool {
        self.origin.starts_with("https://")
    }

    fn cookie_name(&self) -> &'static str {
        if self.is_https() { "__Host-ade" } else { "ade" }
    }

    fn cookie(&self, key: &str, seconds: u32) -> String {
        let name = self.cookie_name();
        let secure = if self.is_https() { "; Secure" } else { "" };
        format!("{name}={key}; Max-Age={seconds}; Path=/; HttpOnly; SameSite=Strict{secure}")
    }

    fn known_phone(&self, app: &App, headers: &HeaderMap) -> Option<Known> {
        let name = self.cookie_name();
        headers
            .get_all(COOKIE)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .flat_map(|value| value.split(';'))
            .filter_map(|cookie| cookie.trim().split_once('='))
            .find(|(key, _)| *key == name)
            .and_then(|(_, key)| app.phones.find(key.as_bytes()))
    }
}

/// The origin exactly as browsers send it. None when it is not one that phones may use.
fn parse_origin(given: &str) -> Option<String> {
    let origin = given
        .strip_suffix('/')
        .unwrap_or(given)
        .to_ascii_lowercase();
    if let Some(port) = origin.strip_prefix("http://localhost:") {
        return is_port(port).then_some(origin);
    }
    // Browsers leave out the usual port.
    let origin = origin.strip_suffix(":443").unwrap_or(&origin);
    let host = origin.strip_prefix("https://")?;
    let (name, port) = match host.split_once(':') {
        Some((name, port)) => (name, Some(port)),
        None => (host, None),
    };
    let is_name = !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-');
    (is_name && port.is_none_or(is_port)).then(|| origin.to_owned())
}

fn is_port(text: &str) -> bool {
    !text.starts_with(['0', '+']) && text.parse::<u16>().is_ok()
}

fn router(app: &Arc<App>) -> Router {
    let for_known_phones = Router::new()
        .route("/me", get(me))
        .route("/leave", post(leave))
        .route("/agents", get(agents))
        .route("/sessions", get(sessions))
        .route("/sessions/{id}/rows", get(rows))
        .route("/sessions/{id}/rows/{row_id}/output", get(output))
        .route("/sessions/{id}/turns", get(session_turns))
        .route("/sessions/{id}/images", get(session_images))
        .route("/sessions/{id}/find", get(find_files))
        .route("/sessions/{id}/commands", get(session_commands))
        .route("/images/{id}", get(image))
        .route(
            "/images",
            post(add_image).route_layer(axum::middleware::from_fn(take_time)),
        )
        .route("/ws", get(web_socket))
        .route_layer(from_fn_with_state(Arc::clone(app), need_phone));
    Router::new()
        .route("/health", get(async || Json(json!({ "ok": true }))))
        .route("/pair", post(pair))
        .merge(for_known_phones)
        .route_layer(axum::middleware::from_fn(need_same_site))
        .fallback_service(get(file).with_state(Arc::clone(app)))
        .layer(DefaultBodyLimit::max(MAX_BODY))
        .layer(from_fn_with_state(Arc::clone(app), guard))
        .with_state(Arc::clone(app))
}

fn door(app: &App) -> &Door {
    app.phone_door
        .as_ref()
        .expect("this port is only served with a door")
}

/// Refuses a wrong `Host` or `Origin`, and adds the headers that every answer needs.
async fn guard(
    State(app): State<Arc<App>>,
    Extension(line): Extension<Arc<Line>>,
    request: Request,
    next: Next,
) -> Response {
    *lock(&line.deadline) = Instant::now() + REQUEST;
    // Tailscale Serve can send requests of several people over one connection.
    line.trusted.store(false, Ordering::Relaxed);
    let door = door(&app);
    let headers = request.headers();
    let right_host = headers
        .get(HOST)
        .is_some_and(|host| host.as_bytes().eq_ignore_ascii_case(door.host().as_bytes()));
    let right_origin = match headers.get(ORIGIN) {
        Some(origin) => origin == door.origin.as_str(),
        // Browsers leave it out when they only read from their own site.
        None => {
            matches!(*request.method(), Method::GET | Method::HEAD) && request.uri().path() != "/ws"
        }
    };
    let mut response = if !right_host {
        refuse(StatusCode::FORBIDDEN, "wrong host")
    } else if !right_origin {
        refuse(StatusCode::FORBIDDEN, "wrong origin")
    } else {
        next.run(request).await
    };
    let headers = response.headers_mut();
    headers.insert(CONTENT_SECURITY_POLICY, door.policy.clone());
    headers.insert(REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    headers.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    headers
        .entry(CACHE_CONTROL)
        .or_insert(HeaderValue::from_static("no-store"));
    response
}

/// Refuses a request that another site made the browser send.
async fn need_same_site(request: Request, next: Next) -> Response {
    match request.headers().get("sec-fetch-site") {
        Some(site) if site != "same-origin" => refuse(StatusCode::FORBIDDEN, "wrong site"),
        _ => next.run(request).await,
    }
}

async fn need_phone(
    State(app): State<Arc<App>>,
    Extension(line): Extension<Arc<Line>>,
    mut request: Request,
    next: Next,
) -> Response {
    let Some(phone) = door(&app).known_phone(&app, request.headers()) else {
        return refuse(StatusCode::UNAUTHORIZED, "this phone is not connected");
    };
    line.trusted.store(true, Ordering::Relaxed);
    request.extensions_mut().insert(phone);
    next.run(request).await
}

/// Only after the check that this is a known phone.
async fn take_time(
    Extension(line): Extension<Arc<Line>>,
    request: Request,
    next: Next,
) -> Response {
    *lock(&line.deadline) = Instant::now() + UPLOAD;
    next.run(request).await
}

async fn file(State(app): State<Arc<App>>, uri: Uri) -> Response {
    let Some(file) = door(&app).files.get(uri.path()) else {
        return refuse(StatusCode::NOT_FOUND, "not found");
    };
    let cache = if file.keep {
        "public, max-age=31536000, immutable"
    } else {
        "no-store"
    };
    let headers = [(CONTENT_TYPE, file.content_type), (CACHE_CONTROL, cache)];
    (headers, file.content.clone()).into_response()
}

#[derive(Deserialize)]
struct Pair {
    code: String,
    name: String,
}

async fn pair(
    State(app): State<Arc<App>>,
    request: Result<Json<Pair>, JsonRejection>,
) -> Result<Response, Failure> {
    let bad = |message: &str| Failure(StatusCode::BAD_REQUEST, message.to_owned());
    // Mistakes in the request use up no try. They are found before the code is looked at.
    let Json(request) = request.map_err(|_| bad("send a code and a name"))?;
    let name = clean_name(&request.name).map_err(bad)?;
    let key = app
        .phones
        .pair(&request.code, name)
        .await?
        .ok_or_else(|| Failure(StatusCode::FORBIDDEN, WRONG_CODE.to_owned()))?;
    let cookie = door(&app).cookie(&key, COOKIE_SECONDS);
    Ok(([(SET_COOKIE, cookie)], Json(json!({ "ok": true }))).into_response())
}

async fn me(Extension(phone): Extension<Known>) -> Json<Value> {
    Json(json!({ "name": phone.name }))
}

async fn leave(
    State(app): State<Arc<App>>,
    Extension(phone): Extension<Known>,
) -> Result<Response, Failure> {
    app.phones.remove(&phone.id).await?;
    let cookie = door(&app).cookie("", 0);
    Ok(([(SET_COOKIE, cookie)], Json(json!({ "ok": true }))).into_response())
}

async fn web_socket(
    State(app): State<Arc<App>>,
    Extension(phone): Extension<Known>,
    Extension(line): Extension<Arc<Line>>,
    upgrade: WebSocketUpgrade,
) -> Response {
    // Before the connection opens, so that removing the phone from now on also closes it.
    let Some(connection) = app.phones.connect(&phone.id) else {
        return refuse(StatusCode::UNAUTHORIZED, "this phone is not connected");
    };
    upgrade
        .max_message_size(MAX_MESSAGE)
        .max_frame_size(MAX_MESSAGE)
        .on_upgrade(move |socket| {
            let tasks = app.tasks.clone();
            tasks.track_future(async move {
                ws::run(socket, app, Some(connection)).await;
                // Counts as an open connection until here.
                drop(line);
            })
        })
}

// ---- Connections ----

/// One open connection.
struct Line {
    /// Whether its last request had a valid cookie.
    trusted: AtomicBool,
    /// When it ends, unless a new request or a WebSocket starts.
    deadline: Mutex<Instant>,
    end: CancellationToken,
}

/// The open connections, oldest first. A line is open as long as something holds it.
#[derive(Default)]
struct Lines(Vec<Weak<Line>>);

impl Lines {
    /// Makes room by ending the oldest connection without a valid cookie. So nobody can
    /// keep phones out by holding connections. None when all of them belong to phones.
    fn add(&mut self) -> Option<Arc<Line>> {
        self.0
            .retain(|line| line.upgrade().is_some_and(|line| !line.end.is_cancelled()));
        if self.0.len() >= MAX_CONNECTIONS {
            let mut open = self.0.iter().filter_map(Weak::upgrade);
            let stranger = open.find(|line| !line.trusted.load(Ordering::Relaxed))?;
            stranger.end.cancel();
        }
        let line = Arc::new(Line {
            trusted: AtomicBool::new(false),
            deadline: Mutex::new(Instant::now() + FIRST_REQUEST),
            end: CancellationToken::new(),
        });
        self.0.push(Arc::downgrade(&line));
        Some(line)
    }
}

/// Serves phones until the server stops.
pub async fn serve(listener: TcpListener, app: Arc<App>) {
    let router = router(&app);
    let mut lines = Lines::default();
    loop {
        let accepted = tokio::select! {
            () = app.stop.cancelled() => return,
            accepted = listener.accept() => accepted,
        };
        let stream = match accepted {
            Ok((stream, _)) => stream,
            Err(error) => {
                // Usually too many open files. Trying again at once would not help.
                log(format_args!("cannot accept a phone connection: {error}"));
                tokio::time::sleep(Duration::from_millis(200)).await;
                continue;
            }
        };
        // Without a line, the connection closes here.
        if let Some(line) = lines.add() {
            app.tasks
                .spawn(serve_line(stream, router.clone(), line, app.stop.clone()));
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
    loop {
        let deadline = *lock(&line.deadline);
        tokio::select! {
            // Ends here when it becomes a WebSocket, which has its own limits. An error means
            // that the other side is gone or does not speak HTTP.
            _ = &mut connection => return,
            () = line.end.cancelled() => return,
            () = stop.cancelled() => return,
            () = tokio::time::sleep_until(deadline) => {
                if *lock(&line.deadline) <= Instant::now() {
                    return;
                }
            }
        }
    }
}
