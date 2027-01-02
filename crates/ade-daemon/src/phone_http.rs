//! The port for phones: its own list of requests, and its own checks. `docs/phone.md` is the
//! contract. Nothing from the desktop's port is here unless the router below names it.

use std::net::Ipv4Addr;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Result, bail};
use axum::extract::rejection::JsonRejection;
use axum::extract::{
    DefaultBodyLimit, Extension, Path as PathOf, Query, Request, State, WebSocketUpgrade,
};
use axum::http::header::{
    CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_TYPE, COOKIE, HOST, ORIGIN, REFERRER_POLICY,
    SET_COOKIE, X_CONTENT_TYPE_OPTIONS,
};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri};
use axum::middleware::{Next, from_fn_with_state};
use axum::response::{AppendHeaders, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::net::TcpListener;

use crate::agents::folder_state;
use crate::http::{
    Failure, Folder, MAX_MESSAGE, NewChosen, NewSession, Settle, add_image, agent_options, agents,
    ask_again, bring_in, copies_space, find_files, folder, image, output, projects, refuse, rows,
    session_changes, session_commands, session_images, session_turns, sessions, settle,
    start_chosen, start_session,
};
use crate::lines::Line;
use crate::phone_files::AppFiles;
use crate::phones::{Known, clean_name};
use crate::push::Target;
use crate::snooze::snooze;
use crate::{App, far, lines, named, setups, ws};

/// How long a request may take, with its answer and the pause after it. Not for WebSockets.
const REQUEST: Duration = Duration::from_secs(60);
/// The same for an image, which can take long over a slow connection, and for a new session, whose
/// copy of the project can be large.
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
            "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; \
             font-src 'self'; manifest-src 'self'; worker-src 'self'; connect-src 'self' {socket}; \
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
        .route("/agents", get(agents))
        .route("/agents/{id}/options", get(agent_options))
        .route("/projects", get(projects))
        .route("/copies/space", get(copies_space))
        .route("/folder", get(known_folder))
        .route(
            "/sessions",
            get(sessions).merge(
                post(create_session)
                    .route_layer(axum::middleware::from_fn(take_time))
                    .layer(DefaultBodyLimit::max(MAX_MESSAGE)),
            ),
        )
        .route(
            "/sessions/setup",
            post(create_chosen)
                .route_layer(axum::middleware::from_fn(take_time))
                .layer(DefaultBodyLimit::max(MAX_MESSAGE)),
        )
        .route("/sessions/{id}/ask-again", post(ask_again))
        .route("/sessions/{id}/settle", post(settle_done))
        .route("/sessions/{id}/snooze", post(snooze))
        .route("/setups", get(setups::list))
        .route("/setups/check", post(setups::check_for_phone))
        .route("/sessions/{id}/changes", get(session_changes))
        .route(
            "/sessions/{id}/bring-in",
            post(bring_in).route_layer(axum::middleware::from_fn(take_time)),
        )
        .route("/sessions/{id}/rows", get(rows))
        .route("/sessions/{id}/rows/{row_id}/output", get(output))
        .route("/sessions/{id}/turns", get(session_turns))
        .route("/sessions/{id}/images", get(session_images))
        .route("/sessions/{id}/find", get(find_files))
        .route("/sessions/{id}/commands", get(session_commands))
        .route("/sessions/{id}/helpers", get(named::offered))
        .route("/images/{id}", get(image))
        .route(
            "/images",
            post(add_image).route_layer(axum::middleware::from_fn(take_time)),
        )
        .route("/ws", get(web_socket))
        .route("/shared", get(machines))
        .route("/push", get(push_state).post(push_on))
        .route("/push/off", post(push_off))
        .route("/far/{machine}", get(far::open))
        .route("/far/{machine}/ws", get(far::web_socket))
        .route(
            "/far/{machine}/{*path}",
            get(far::ask)
                .post(far::ask)
                .layer(DefaultBodyLimit::max(MAX_MESSAGE)),
        )
        .route_layer(axum::middleware::from_fn(until_removed))
        // It removes the phone itself, and still has to answer.
        .route("/leave", post(leave))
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
    line.give(REQUEST);
    // Tailscale Serve can send requests of several people over one connection.
    line.trust(None);
    let door = door(&app);
    let headers = request.headers();
    let right_host = headers
        .get(HOST)
        .is_some_and(|host| host.as_bytes().eq_ignore_ascii_case(door.host().as_bytes()));
    let right_origin = match headers.get(ORIGIN) {
        Some(origin) => origin == door.origin.as_str(),
        // Browsers leave it out when they only read from their own site.
        None => {
            let path = request.uri().path();
            matches!(*request.method(), Method::GET | Method::HEAD) && !path.ends_with("/ws")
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
        return not_connected();
    };
    line.trust(Some(&phone.id));
    request.extensions_mut().insert(phone);
    next.run(request).await
}

/// Images of the sessions must not stay in the browser. Not every browser knows this header.
const FORGET: (HeaderName, HeaderValue) = (
    HeaderName::from_static("clear-site-data"),
    HeaderValue::from_static("\"cache\""),
);

fn not_connected() -> Response {
    let answer = refuse(StatusCode::UNAUTHORIZED, "this phone is not connected");
    ([FORGET], answer).into_response()
}

/// Ends a request of a phone that is removed meanwhile, for example while it still sends its text.
async fn until_removed(
    Extension(phone): Extension<Known>,
    request: Request,
    next: Next,
) -> Response {
    tokio::select! {
        // First, so that nothing goes one step further after the removal.
        biased;
        () = phone.removed.cancelled() => not_connected(),
        answer = next.run(request) => answer,
    }
}

/// Only after the check that this is a known phone.
/// Settling ends what still waits for the user in a session. A phone can't see all of that.
async fn settle_done(
    app: State<Arc<App>>,
    id: PathOf<String>,
    request: Result<Json<Settle>, JsonRejection>,
) -> Result<Json<Value>, Failure> {
    let request = request.map(|Json(mut wanted)| {
        wanted.only_done = true;
        Json(wanted)
    });
    settle(app, id, request).await
}

async fn take_time(
    Extension(line): Extension<Arc<Line>>,
    request: Request,
    next: Next,
) -> Response {
    line.give(UPLOAD);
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
    Ok((
        AppendHeaders([(SET_COOKIE, cookie)]),
        [FORGET],
        Json(json!({ "ok": true })),
    )
        .into_response())
}

/// The names of the other servers, and nothing else of what they share.
async fn machines(State(app): State<Arc<App>>) -> Result<Json<Value>, Failure> {
    let machines = app.shared.machines().await?;
    let me = machines.first().map(|one| one.id.clone());
    Ok(Json(json!({ "me": me, "machines": machines })))
}

fn no_project() -> Failure {
    Failure(StatusCode::BAD_REQUEST, far::NO_PROJECT.to_owned())
}

/// A phone can't look for folders.
async fn known_folder(
    State(app): State<Arc<App>>,
    wanted: Query<Folder>,
) -> Result<Json<Value>, Failure> {
    if !crate::projects::has(&app.store, &wanted.path) {
        return Err(no_project());
    }
    folder(wanted).await
}

async fn create_session(
    State(app): State<Arc<App>>,
    request: Result<Json<NewSession>, JsonRejection>,
) -> Result<Json<Value>, Failure> {
    let bad = |message: String| Failure(StatusCode::BAD_REQUEST, message);
    let Json(mut request) = request.map_err(|error| bad(error.body_text()))?;
    check_new(&app, &mut request).await?;
    start_session(app, request).await
}

async fn create_chosen(
    State(app): State<Arc<App>>,
    request: Result<Json<NewChosen>, JsonRejection>,
) -> Result<Json<Value>, Failure> {
    let bad = |error: JsonRejection| Failure(StatusCode::BAD_REQUEST, error.body_text());
    let Json(mut request) = request.map_err(bad)?;
    check_new(&app, &mut request.session).await?;
    start_chosen(app, request).await
}

async fn check_new(app: &App, new: &mut NewSession) -> Result<(), Failure> {
    if !crate::projects::has(&app.store, &new.folder) {
        return Err(no_project());
    }
    let bad = |message: String| Failure(StatusCode::BAD_REQUEST, message);
    // Nobody sits at the computer to see what an agent does to files that are not saved in Git.
    new.worktree = folder_state(&new.folder).await.map_err(bad)?.git;
    Ok(())
}

async fn push_state(
    State(app): State<Arc<App>>,
    Extension(phone): Extension<Known>,
) -> Json<Value> {
    let on = app.phones.has_push(&phone.id);
    Json(json!({ "key": app.push.public_key(), "on": on }))
}

async fn push_on(
    State(app): State<Arc<App>>,
    Extension(phone): Extension<Known>,
    target: Result<Json<Target>, JsonRejection>,
) -> Result<Json<Value>, Failure> {
    let bad = || {
        let text = "ADE cannot send notifications to this browser";
        Failure(StatusCode::BAD_REQUEST, text.to_owned())
    };
    // The address is a secret, so the error says nothing about it.
    let Json(target) = target.map_err(|_| bad())?;
    if !app.push.may_send_to(&target) {
        return Err(bad());
    }
    app.phones.set_push(&phone.id, Some(target)).await?;
    Ok(Json(json!({ "ok": true })))
}

async fn push_off(
    State(app): State<Arc<App>>,
    Extension(phone): Extension<Known>,
) -> Result<Json<Value>, Failure> {
    app.phones.set_push(&phone.id, None).await?;
    Ok(Json(json!({ "ok": true })))
}

async fn web_socket(
    State(app): State<Arc<App>>,
    Extension(phone): Extension<Known>,
    Extension(line): Extension<Arc<Line>>,
    upgrade: WebSocketUpgrade,
) -> Response {
    // Before the connection opens, so that removing the phone from now on also closes it.
    let Some(connection) = app.phones.connect(&phone.id, None) else {
        return not_connected();
    };
    upgrade
        .max_message_size(MAX_MESSAGE)
        .max_frame_size(MAX_MESSAGE)
        .on_upgrade(move |socket| {
            let tasks = app.tasks.clone();
            tasks.track_future(async move {
                tokio::select! {
                    biased;
                    () = line.ended() => {}
                    () = ws::run(socket, app, ws::Visitor::Phone(connection)) => {}
                }
                // Counts as an open connection until here.
                drop(line);
            })
        })
}

/// Serves phones until the server stops.
pub async fn serve(listener: TcpListener, app: Arc<App>) {
    lines::serve(listener, router(&app), app.tasks.clone(), app.stop.clone()).await;
}
