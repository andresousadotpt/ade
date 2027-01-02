//! HTTP requests, and the checks that every request must pass.

use std::collections::HashSet;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::anyhow;
use axum::body::Body;
use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, Query, Request, State, WebSocketUpgrade};
use axum::http::header::{
    ACCESS_CONTROL_ALLOW_HEADERS, ACCESS_CONTROL_ALLOW_METHODS, ACCESS_CONTROL_ALLOW_ORIGIN,
    ACCESS_CONTROL_MAX_AGE, AUTHORIZATION, CACHE_CONTROL, CONTENT_TYPE, HOST, ORIGIN, VARY,
    X_CONTENT_TYPE_OPTIONS,
};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::{Next, from_fn_with_state};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use futures_util::StreamExt;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use tokio::sync::oneshot;
use zeroize::Zeroizing;

use crate::agents::{Command, Task, folder_state, project_of};
use crate::connected;
use crate::conversation::{Approval, NotTaken, SecretAnswer, Taken, cleans_up};
use crate::copies;
use crate::last_use;
use crate::lines::Line;
use crate::load::Load;
use crate::model::{Begun, Environment, Image, ProposalState, Session, Status};
use crate::options::Chosen;
use crate::outside::{CodeRef, Outside};
use crate::processes;
use crate::search::{self, Finds};
use crate::secret::Secret;
use crate::shared;
use crate::shared::boxes::{SealedBox, write_box};
use crate::shared::change::MAX_MACHINES;
use crate::snooze::snooze;
use crate::store::Work;
use crate::variables::{self, Kind, New, Refusal};
use crate::ws::Visitor;
use crate::{
    App, back, branch, changes, content, files, find, images, log, mcp, memory, named,
    project_commands, several, side, store, terminal, turns, written, ws,
};

const ORIGINS: [&str; 2] = ["app://ade", "http://localhost:5173"];
/// How long an app on another machine gets for a request with an answer: first without a pass, and
/// then with it. Images can take long over a slow connection.
const FIRST_ANSWER: Duration = Duration::from_secs(10);
const FAR_REQUEST: Duration = Duration::from_secs(10 * 60);
/// Bounds a load to what the writer can surely save in time.
const MAX_UPDATES_PER_SECOND: u32 = 20_000;
const MAX_LINK: usize = 2_048;
/// Larger WebSocket messages end the connection.
pub const MAX_MESSAGE: usize = 1024 * 1024;
/// How much of a file that is too large is read and thrown away.
const MAX_IGNORED: usize = 100 * 1024 * 1024;
/// Room for 200 values of 32 KiB, also when JSON makes them longer.
const MAX_VARIABLES_BODY: usize = 16 * 1024 * 1024;

/// What an app can ask, on this computer or on another one.
fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/health", get(async || Json(json!({ "ok": true }))))
        .route("/agents", get(agents))
        .route("/sessions", get(sessions).post(create_session))
        .route("/sessions/outside", post(create_guarded))
        .route("/sessions/setup", post(create_chosen))
        .route("/sessions/several", post(several::create))
        .route("/sessions/{id}/result", get(several::result))
        .route("/sessions/{id}/keep", post(several::keep))
        .route("/sessions/{id}/ask-again", post(ask_again))
        .route("/sessions/{id}/items", post(add_item))
        .route("/sessions/{id}/push", get(branch::show).post(branch::push))
        .route("/sessions/{id}/proposals/{row_id}", post(answer_proposal))
        .route("/agents/{id}/options", get(agent_options))
        .route("/folder", get(folder))
        .route("/projects", get(projects))
        .route("/sessions/{id}/changes", get(session_changes))
        .route("/sessions/{id}/options", get(session_options))
        .route("/sessions/{id}/commands", get(session_commands))
        .route("/sessions/{id}/helpers", get(named::offered))
        .route("/sessions/{id}/settle", post(settle))
        .route("/sessions/{id}/back", get(back::show).post(back::go))
        .route("/sessions/{id}/snooze", post(snooze))
        .route("/sessions/{id}/news", post(crate::news::news))
        .route("/sessions/{id}/side", post(ask_side))
        .route("/sessions/{id}/side/end", post(end_side))
        .route("/sessions/{id}/bring-in", post(bring_in))
        .route("/sessions/{id}/rows", get(rows))
        .route("/sessions/{id}/rows/{row_id}/output", get(output))
        .route("/sessions/{id}/turns", get(session_turns))
        .route("/sessions/{id}/images", get(session_images))
        .route("/sessions/{id}/files", get(list_files))
        .route("/sessions/{id}/file", get(read_file))
        .route("/sessions/{id}/find", get(find_files))
        .route("/sessions/{id}/search", get(search_text))
        .route("/sessions/{id}/written", get(written))
        .route("/search", get(search_all))
        .route("/images", post(add_image))
        .route("/images/{id}", get(image))
        .route("/sessions/{id}/secrets/{row_id}", post(answer_secret))
        .route("/sessions/{id}/commands/{row_id}", post(answer_command))
        .route("/variables", get(list_variables).post(add_variables))
        .route("/variables/found", post(save_found))
        .route("/variables/{id}", post(change_variable))
        .route("/variables/{id}/accept", post(accept_variable))
        .route("/variables/{id}/remove", post(remove_variable))
        .route("/variables/{id}/seal", post(seal_variable))
        .route("/runs", get(runs))
        .route("/runs/{id}", post(answer_run))
        .route("/runs/{id}/forget", post(forget_run))
        .route("/computer", get(computer))
        .route("/copies/space", get(copies_space))
        .route("/copies/remove", post(remove_copy))
        .route("/phones", get(phones))
        .route("/phones/code", post(phone_code))
        .route("/phones/{id}/remove", post(remove_phone))
        .route("/about", get(about))
        .route("/processes", get(processes))
        .route("/port/{port}", get(crate::ports::open))
        .merge(shared::app::routes())
        .merge(crate::links::app::routes())
        .merge(connected::routes())
        .merge(crate::market::routes())
        .merge(crate::setups::routes())
        .merge(crate::project_commands::routes())
        .merge(crate::schedules::routes())
        .merge(crate::usage::routes())
        .merge(crate::clean::routes())
        .merge(crate::rules::routes())
}

pub fn router(app: &Arc<App>) -> Router {
    let mut router = routes()
        .merge(shared::app::at_home())
        .merge(connected::at_home())
        .merge(crate::restart::at_home())
        .route("/ws", get(web_socket))
        .route("/diff/bench", get(diff));
    if app.bench {
        router = router
            .route("/bench/load", post(load))
            .route("/bench/stop", post(stop))
            .route("/bench/drop", post(drop_sockets))
            .route("/bench/memory", get(memory_use));
    }
    let router = router
        .merge(crate::install::routes())
        .merge(crate::backup::routes())
        .merge(crate::codehosts::routes())
        // Written out, so that the guard also stands before unknown addresses after the merge.
        .fallback(async || StatusCode::NOT_FOUND)
        .layer(from_fn_with_state(Arc::clone(app), only_controls))
        .layer(from_fn_with_state(Arc::clone(app), guard))
        .with_state(Arc::clone(app));
    if app.client {
        // Nothing of an agent or a terminal runs here.
        return router;
    }
    router
        // Outside the guard: this has its own checks, and the app's token does not open it.
        .merge(mcp::router(app))
        .merge(terminal::router(app))
}

pub const ONLY_CONTROLS: &str = "This computer only controls other computers";

async fn only_controls(State(app): State<Arc<App>>, request: Request, next: Next) -> Response {
    let changes = request.method() != Method::GET && request.method() != Method::HEAD;
    if app.client && changes && !may_change_on_client(request.uri().path()) {
        return refuse(StatusCode::CONFLICT, ONLY_CONTROLS);
    }
    next.run(request).await
}

/// What can be changed on a computer that runs no agents.
fn may_change_on_client(path: &str) -> bool {
    path == "/copies/remove"
        || path == "/cleanup"
        || path == "/setups"
        || path.starts_with("/setups/") && path.ends_with("/remove")
        || path == "/tools/await"
        || path == "/market/look"
        || path == "/market/search"
        || ["/shared/", "/servers/", "/installs", "/backup/", "/code/"]
            .iter()
            .any(|begin| path.starts_with(begin))
}

/// The same for the apps of other machines, on the port for machines. They show a pass.
pub fn for_machines(app: &Arc<App>) -> Router {
    routes()
        .route("/ws", get(far_web_socket))
        .fallback(async || StatusCode::NOT_FOUND)
        .layer(from_fn_with_state(Arc::clone(app), guard_far))
        .with_state(Arc::clone(app))
}

/// Refuses requests with a wrong `Host`, `Origin` or token.
async fn guard(State(app): State<Arc<App>>, request: Request, next: Next) -> Response {
    if !host_is_local(request.headers()) {
        return refuse(StatusCode::FORBIDDEN, "wrong host");
    }
    let may = |token: &[u8]| app.token_matches(token);
    checked(request, next, may).await
}

/// The address of this computer can have any name for another one, so there is no check of `Host`.
/// Without cookies, a web page that gets here by a trick has nothing to show.
async fn guard_far(
    State(app): State<Arc<App>>,
    Extension(line): Extension<Arc<Line>>,
    request: Request,
    next: Next,
) -> Response {
    line.trust(None);
    line.give(FIRST_ANSWER);
    let may = |pass: &[u8]| {
        let from = app.shared.passes.find(pass);
        if let Some((machine, end)) = &from {
            line.trust(Some(machine));
            line.end_with(end.clone());
            line.give(FAR_REQUEST);
        }
        from.is_some()
    };
    checked(request, next, may).await
}

/// Refuses requests with a wrong `Origin`, or without what `may` wants to see.
async fn checked(request: Request, next: Next, may: impl FnOnce(&[u8]) -> bool) -> Response {
    let origin = match request.headers().get(ORIGIN) {
        None => None,
        Some(origin) if ORIGINS.iter().any(|allowed| origin == allowed) => Some(origin.clone()),
        Some(_) => return refuse(StatusCode::FORBIDDEN, "wrong origin"),
    };

    // A browser asks before a request with a token, and cannot send the token while asking.
    let mut response = if origin.is_some() && request.method() == Method::OPTIONS {
        (
            StatusCode::NO_CONTENT,
            [
                (ACCESS_CONTROL_ALLOW_METHODS, "GET, POST"),
                (ACCESS_CONTROL_ALLOW_HEADERS, "authorization, content-type"),
                (ACCESS_CONTROL_MAX_AGE, "600"),
            ],
        )
            .into_response()
    } else if is_open(request.uri().path()) || token_of(request.headers()).is_some_and(may) {
        next.run(request).await
    } else {
        refuse(StatusCode::UNAUTHORIZED, "wrong or missing token")
    };

    let headers = response.headers_mut();
    headers.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    if let Some(origin) = origin {
        headers.insert(ACCESS_CONTROL_ALLOW_ORIGIN, origin);
        headers.insert(VARY, HeaderValue::from_static("origin"));
    }
    response
}

/// `/ws` checks the token in its first message, because browsers cannot add a header there. And a
/// browser that comes back from a sign-in has no token at all.
fn is_open(path: &str) -> bool {
    path == "/health" || path == "/ws" || path == connected::SIGNED_IN
}

pub fn host_is_local(headers: &HeaderMap) -> bool {
    let Some(host) = headers.get(HOST).and_then(|host| host.to_str().ok()) else {
        return false;
    };
    let name = match host.rsplit_once(':') {
        Some((name, port)) if port.parse::<u16>().is_ok() => name,
        _ => host,
    };
    name == "127.0.0.1" || name.eq_ignore_ascii_case("localhost")
}

fn token_of(headers: &HeaderMap) -> Option<&[u8]> {
    let value = headers.get(AUTHORIZATION)?;
    value.as_bytes().strip_prefix(b"Bearer ")
}

pub fn refuse(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

/// An error that becomes an HTTP answer.
#[derive(Debug)]
pub struct Failure(pub StatusCode, pub String);

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        refuse(self.0, &self.1)
    }
}

impl From<anyhow::Error> for Failure {
    fn from(error: anyhow::Error) -> Self {
        log(format_args!("a request failed: {error:#}"));
        Self(StatusCode::INTERNAL_SERVER_ERROR, "server error".to_owned())
    }
}

pub fn not_found(what: &str) -> Failure {
    Failure(StatusCode::NOT_FOUND, format!("unknown {what}"))
}

async fn web_socket(State(app): State<Arc<App>>, upgrade: WebSocketUpgrade) -> Response {
    upgrade
        .max_message_size(MAX_MESSAGE)
        .max_frame_size(MAX_MESSAGE)
        .on_upgrade(move |socket| {
            // Tracked, so that the server can wait for it at the end.
            let tasks = app.tasks.clone();
            tasks.track_future(ws::run(socket, app, Visitor::App))
        })
}

/// For an app on another machine. Its line stays in the list of connections until it has shown a
/// pass, so strangers can't hold many of these.
async fn far_web_socket(
    State(app): State<Arc<App>>,
    Extension(line): Extension<Arc<Line>>,
    upgrade: WebSocketUpgrade,
) -> Response {
    upgrade
        .max_message_size(MAX_MESSAGE)
        .max_frame_size(MAX_MESSAGE)
        .on_upgrade(move |socket| {
            let tasks = app.tasks.clone();
            tasks.track_future(ws::run(socket, app, Visitor::FarApp(line)))
        })
}

async fn about(State(app): State<Arc<App>>) -> Result<Json<Value>, Failure> {
    let about = tokio::task::spawn_blocking(move || app.meter.read(&app.data));
    Ok(Json(json!(about.await.map_err(|error| anyhow!(error))??)))
}

async fn processes(State(app): State<Arc<App>>) -> Result<Json<Value>, Failure> {
    let read = tokio::task::spawn_blocking(move || processes::read(&app.agents.running));
    Ok(Json(json!(read.await.map_err(|error| anyhow!(error))??)))
}

pub async fn sessions(State(app): State<Arc<App>>) -> Json<Value> {
    Json(json!({ "sessions": app.store.list() }))
}

pub async fn agents(State(app): State<Arc<App>>) -> Result<Json<Value>, Failure> {
    let read = |conn: &_| Ok((store::read_all_abilities(conn)?, last_use::read_all(conn)?));
    let (abilities, last) = app.store.read(read).await?;
    let agents: Vec<_> = app
        .agents
        .list()
        .into_iter()
        .map(|(id, known)| {
            let sees_images = abilities.get(&id).map(|abilities| abilities.sees_images);
            let (name, icon) = (&known.program.name, &known.icon);
            let asks = known.program.ask_mode.is_some();
            json!({
                "id": id,
                "name": name,
                "icon": icon,
                "seesImages": sees_images,
                "asks": asks,
                "last": last.get(&id).filter(|last| last.program == known.print()),
            })
        })
        .collect();
    Ok(Json(json!({ "agents": agents })))
}

#[derive(Serialize, Deserialize)]
pub struct NewSession {
    agent: String,
    pub folder: String,
    text: String,
    #[serde(default)]
    images: Vec<String>,
    #[serde(default)]
    pub worktree: bool,
    #[serde(default)]
    options: Chosen,
}

async fn create_session(
    State(app): State<Arc<App>>,
    request: Result<Json<NewSession>, JsonRejection>,
) -> Result<Json<Value>, Failure> {
    let request = request.map_err(|error| Failure(StatusCode::BAD_REQUEST, error.body_text()))?;
    start_session(app, request.0).await
}

#[derive(Deserialize)]
struct NewGuarded {
    #[serde(flatten)]
    session: NewSession,
    title: String,
    outside: Outside,
}

/// A path of its own, so that an older server, which has no rules for such a text, says no.
async fn create_guarded(
    State(app): State<Arc<App>>,
    request: Result<Json<NewGuarded>, JsonRejection>,
) -> Result<Json<Value>, Failure> {
    let request = request.map_err(|error| Failure(StatusCode::BAD_REQUEST, error.body_text()))?;
    let NewGuarded {
        session,
        title,
        outside,
    } = request.0;
    start_with(app, session, Some((title, outside)), Begun::default()).await
}

/// With choices that came after the first version. `docs/setups.md` is the contract.
#[derive(Serialize, Deserialize)]
pub struct NewChosen {
    #[serde(flatten)]
    pub session: NewSession,
    #[serde(flatten)]
    begun: Begun,
    /// The names that need a value.
    #[serde(default)]
    variables: Vec<String>,
}

/// A path of its own, so that an older server says no, and does not start without a part of it.
async fn create_chosen(
    State(app): State<Arc<App>>,
    request: Result<Json<NewChosen>, JsonRejection>,
) -> Result<Json<Value>, Failure> {
    let request = request.map_err(|error| Failure(StatusCode::BAD_REQUEST, error.body_text()))?;
    start_chosen(app, request.0).await
}

pub async fn start_chosen(app: Arc<App>, new: NewChosen) -> Result<Json<Value>, Failure> {
    let NewChosen {
        session,
        begun,
        variables,
    } = new;
    crate::setups::check_choices(&app, &session.folder, &session.agent, &begun, &variables).await?;
    start_with(app, session, None, begun).await
}

pub async fn ask_again(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, Failure> {
    let work = store::Work {
        ask_again: true,
        ..store::Work::default()
    };
    let gone = |_| Failure(StatusCode::NOT_FOUND, "This session is gone".to_owned());
    let saved = app.store.save(&id, work).map_err(gone)?;
    let saved = saved.await.map_err(|error| anyhow!(error))?;
    saved.map_err(|error| anyhow!(error))?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn start_session(app: Arc<App>, request: NewSession) -> Result<Json<Value>, Failure> {
    start_with(app, request, None, Begun::default()).await
}

async fn start_with(
    app: Arc<App>,
    request: NewSession,
    outside: Option<(String, Outside)>,
    begun: Begun,
) -> Result<Json<Value>, Failure> {
    let bad = |message: String| Failure(StatusCode::BAD_REQUEST, message);
    let task = Task {
        agent: request.agent,
        folder: request.folder,
        text: request.text,
        images: app.agents.images.find(request.images).await.map_err(bad)?,
        worktree: request.worktree,
        options: request.options,
        outside,
        begin: None,
        begun,
        schedule: None,
    };
    // Goes on when the app is gone, so that no half of a copy stays behind.
    let agents = Arc::clone(&app.agents);
    let created = app.tasks.spawn(async move { agents.create(task).await });
    let session = created
        .await
        .map_err(|error| anyhow!(error))??
        .map_err(bad)?;
    Ok(Json(json!({ "session": session })))
}

pub async fn projects(State(app): State<Arc<App>>) -> Result<Json<Value>, Failure> {
    let projects = crate::projects::list(&app.store, crate::projects::MOST).await?;
    Ok(Json(json!({ "projects": projects })))
}

#[derive(Deserialize)]
pub struct Folder {
    pub path: String,
}

pub async fn folder(Query(folder): Query<Folder>) -> Result<Json<Value>, Failure> {
    let state = folder_state(&folder.path)
        .await
        .map_err(|problem| Failure(StatusCode::BAD_REQUEST, problem))?;
    Ok(Json(json!({
        "git": state.git,
        "branch": state.branch,
        "dirty": state.dirty,
        "project": state.project,
        "origin": state.origin,
        "commits": state.commits,
    })))
}

pub async fn session_changes(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, Failure> {
    if app.store.session_num(&id).is_none() {
        return Err(not_found("session"));
    }
    let changes = changes::look(&app.agents, &id).await.map_err(|error| {
        let message = format!("ADE cannot see the changes: {error}");
        Failure(StatusCode::INTERNAL_SERVER_ERROR, message)
    })?;
    Ok(Json(match changes {
        None => json!({ "git": false }),
        Some(changes) => {
            let mut answer = json!(changes);
            answer["git"] = true.into();
            answer
        }
    }))
}

pub async fn agent_options(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, Failure> {
    if app.agents.program(&id).is_none() {
        return Err(not_found("agent"));
    }
    Ok(Json(json!({ "options": app.agents.offers(&id).await? })))
}

async fn session_options(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, Failure> {
    if app.store.session_num(&id).is_none() {
        return Err(not_found("session"));
    }
    Ok(Json(
        json!({ "options": app.agents.session_offers(&id).await? }),
    ))
}

pub async fn session_commands(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, Failure> {
    if app.store.session_num(&id).is_none() {
        return Err(not_found("session"));
    }
    let commands = app.agents.session_commands(&id).await?;
    Ok(Json(json!({ "commands": commands })))
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settle {
    pub settled: bool,
    /// For a phone: not while a value, a command or a text to send waits for the user.
    #[serde(default)]
    pub only_done: bool,
}

pub async fn settle(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    request: Result<Json<Settle>, JsonRejection>,
) -> Result<Json<Value>, Failure> {
    let request = request.map_err(|error| Failure(StatusCode::BAD_REQUEST, error.body_text()))?;
    let settled = request.0.settled;
    if app.store.session_num(&id).is_none() {
        return Err(not_found("session"));
    }
    let is_done = |session: Session| session.status == Status::Done;
    let was_settled = app.agents.session(&id).is_some_and(|one| one.settled);
    if settled && request.0.only_done && !app.agents.session(&id).is_some_and(is_done) {
        return Err(Failure(
            StatusCode::CONFLICT,
            "something in this session still waits for you on the computer".to_owned(),
        ));
    }
    // A settled one has nothing open, and can still clean up.
    if settled
        && !was_settled
        && let Err(problem) = app.agents.settle(&id).await
    {
        return Err(Failure(StatusCode::CONFLICT, problem));
    }
    let work = Work {
        settled: Some(settled),
        cleans_up: settled && app.agents.session(&id).is_some_and(|one| cleans_up(&one)),
        ..Work::default()
    };
    let saved = app.store.save(&id, work)?.await;
    match saved.map_err(|error| anyhow!(error))? {
        Err(problem) if problem == store::LEAVING => {
            return Err(Failure(StatusCode::CONFLICT, problem));
        }
        saved => saved.map_err(|error| anyhow!(error))?,
    };
    match app.agents.session(&id) {
        Some(session) if session.settled == settled => {
            if settled {
                // Nobody has to wait for its end.
                let agents = Arc::clone(&app.agents);
                let cleans_up = cleans_up(&session);
                app.tasks.spawn(async move {
                    side::stop(&agents, &id).await;
                    if cleans_up && let Err(error) = project_commands::clean_up(&agents, &id).await
                    {
                        log(format_args!("{id}: cannot clean up: {error:#}"));
                    }
                });
            }
            Ok(Json(json!({ "session": session })))
        }
        _ => Err(Failure(
            StatusCode::CONFLICT,
            "only a session that is done, and where no message waits, can be settled".to_owned(),
        )),
    }
}

#[derive(Deserialize)]
struct AskSide {
    text: String,
}

/// Asks a question about a session. `docs/beside-the-chat.md` is the contract.
async fn ask_side(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    request: Result<Json<AskSide>, JsonRejection>,
) -> Result<Json<Value>, Failure> {
    let request = request.map_err(|error| Failure(StatusCode::BAD_REQUEST, error.body_text()))?;
    let text = request.0.text;
    if app.store.session_num(&id).is_none() {
        return Err(not_found("session"));
    }
    // Goes on when the app is gone, so that a saved question also gets to the agent.
    let agents = Arc::clone(&app.agents);
    let asked = app
        .tasks
        .spawn(async move { side::ask(&agents, &id, text).await });
    let asked = asked.await.map_err(|error| anyhow!(error))??;
    let session = asked.map_err(|problem| Failure(StatusCode::CONFLICT, problem))?;
    Ok(Json(json!({ "session": session })))
}

async fn end_side(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, Failure> {
    let agents = Arc::clone(&app.agents);
    let ended = app
        .tasks
        .spawn(async move { side::forget(&agents, &id).await });
    let ended = ended.await.map_err(|error| anyhow!(error))??;
    ended.map_err(|problem| Failure(StatusCode::CONFLICT, problem))?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BringIn {
    row_id: String,
}

/// Changes the files of the session as a helper did in its copy.
pub async fn bring_in(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    request: Result<Json<BringIn>, JsonRejection>,
) -> Result<Json<Value>, Failure> {
    let request = request.map_err(|error| Failure(StatusCode::BAD_REQUEST, error.body_text()))?;
    let row_id = request.0.row_id;
    // Goes on when the app is gone, so that no half of it stays.
    let (tasks, app) = (app.tasks.clone(), Arc::clone(&app));
    let brought = tasks.spawn(async move { crate::helpers::bring_in(&app, &id, row_id).await });
    let files = brought.await.map_err(|error| anyhow!(error))?;
    let files = files.map_err(|problem| Failure(StatusCode::CONFLICT, problem))?;
    Ok(Json(json!({ "files": files })))
}

#[derive(Deserialize)]
struct Item {
    item: CodeRef,
}

/// The session belongs to this issue or request from now on. This is only for the lists.
async fn add_item(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    request: Result<Json<Item>, JsonRejection>,
) -> Result<Json<Value>, Failure> {
    let bad = |message| Failure(StatusCode::BAD_REQUEST, message);
    let Item { item } = request.map_err(|error| bad(error.body_text()))?.0;
    item.check().map_err(bad)?;
    if !app.agents.is_live(&id) {
        return Err(not_found("session"));
    }
    let work = Work {
        item: Some(item),
        ..Work::default()
    };
    let saved = app.store.save(&id, work)?.await;
    saved
        .map_err(|error| anyhow!(error))?
        .map_err(|error| anyhow!(error))?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Sent {
    Sent,
    Declined,
}

#[derive(Deserialize)]
struct AnswerProposal {
    state: Sent,
    /// Where it is now.
    url: Option<String>,
}

async fn answer_proposal(
    State(app): State<Arc<App>>,
    Path((id, row_id)): Path<(String, String)>,
    body: Body,
) -> Result<Json<Value>, Failure> {
    let AnswerProposal { state, url } = read_private(body).await?;
    let is_link = |url: &String| {
        let plain = url.len() <= MAX_LINK && url.bytes().all(|byte| byte.is_ascii_graphic());
        plain
            && ["https://", "http://"]
                .iter()
                .any(|web| url.starts_with(web))
    };
    if url.as_ref().is_some_and(|url| !is_link(url)) {
        let message = "this is no address".to_owned();
        return Err(Failure(StatusCode::BAD_REQUEST, message));
    }
    if !matches!(
        open_row(&app, &id, &row_id).await?,
        Some(store::OwnRow::Proposal)
    ) {
        return Err(not_found("request"));
    }
    let state = match state {
        Sent::Sent => ProposalState::Sent,
        Sent::Declined => ProposalState::Declined,
    };
    answer_row(&app, &id, |reply| Command::Propose {
        row_id,
        state,
        url,
        reply,
    })
    .await
}

#[derive(Deserialize)]
pub struct Page {
    start: Option<i64>,
    limit: Option<i64>,
}

pub async fn rows(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    Query(page): Query<Page>,
) -> Result<Json<Value>, Failure> {
    let num = app
        .store
        .session_num(&id)
        .ok_or_else(|| not_found("session"))?;
    let limit = page.limit.unwrap_or(100).clamp(1, 200);
    let page = app
        .store
        .read(move |conn| store::read_rows(conn, num, page.start, limit))
        .await?;
    Ok(Json(json!({
        "seq": page.session.last_seq,
        "session": page.session,
        "rows": page.rows,
        "plan": page.plan,
        "open": page.open,
        "back": page.back,
    })))
}

pub async fn session_turns(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, Failure> {
    let num = app
        .store
        .session_num(&id)
        .ok_or_else(|| not_found("session"))?;
    let turns = app
        .store
        .read(move |conn| turns::read(conn, num, Some(0)))
        .await?;
    let turns: Vec<_> = turns.into_iter().map(|last| last.turn).collect();
    Ok(Json(json!({ "turns": turns })))
}

// ---- Images ----

pub async fn session_images(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, Failure> {
    let num = app
        .store
        .session_num(&id)
        .ok_or_else(|| not_found("session"))?;
    let images = app
        .store
        .read(move |conn| store::read_images(conn, num))
        .await?;
    let images: Vec<_> = images
        .into_iter()
        .map(|(row, image)| json!({ "row": row, "image": image }))
        .collect();
    Ok(Json(json!({ "images": images })))
}

#[derive(Deserialize)]
pub struct Name {
    #[serde(default)]
    name: String,
}

pub async fn add_image(
    State(app): State<Arc<App>>,
    Query(Name { name }): Query<Name>,
    body: Body,
) -> Result<Json<Value>, Failure> {
    let bad = |message: &str| Failure(StatusCode::BAD_REQUEST, message.to_owned());
    let content = read_body(body).await.map_err(bad)?;
    let image = app.agents.images.add(content, &name).await?;
    let image = image.ok_or_else(|| {
        bad("this is not a PNG, JPEG, GIF or WebP image, or it has too many pixels")
    })?;
    Ok(Json(json!({ "image": image })))
}

/// Reads a file that the app sends.
async fn read_body(body: Body) -> Result<Vec<u8>, &'static str> {
    let mut parts = body.into_data_stream();
    let mut content = Vec::new();
    let mut bytes = 0;
    while let Some(part) = parts.next().await {
        let part = part.map_err(|_| "the image did not arrive completely")?;
        bytes += part.len();
        if bytes <= images::MAX_BYTES {
            content.extend_from_slice(&part);
        } else if bytes > MAX_IGNORED {
            break;
        }
        // Most clients read no answer before they have sent everything.
    }
    if bytes > images::MAX_BYTES {
        return Err("the image is larger than 10 MiB");
    }
    Ok(content)
}

pub async fn image(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
) -> Result<Response, Failure> {
    let known = app.store.read(move |conn| store::read_image(conn, &id));
    let image: Image = known.await?.ok_or_else(|| not_found("image"))?;
    let content = app.agents.images.content(&image).await.map_err(|error| {
        log(format_args!("cannot read an image: {error}"));
        not_found("image")
    })?;
    let headers = [
        (CONTENT_TYPE, image.kind.mime_type()),
        // The id stands for this content, so it never changes.
        (CACHE_CONTROL, "private, max-age=31536000, immutable"),
    ];
    Ok((headers, content).into_response())
}

// ---- The files of a session ----

#[derive(Deserialize)]
struct FilePath {
    #[serde(default)]
    path: String,
}

/// The folder of a session, and the path inside it that the app asks for.
fn place(app: &App, id: &str, path: &str) -> Result<(PathBuf, PathBuf), Failure> {
    let session = app.agents.session(id).ok_or_else(|| not_found("session"))?;
    let bad = |message: &str| Failure(StatusCode::BAD_REQUEST, message.to_owned());
    let folder = session
        .folder
        .ok_or_else(|| bad("this session has no folder"))?;
    let path = files::relative(path).ok_or_else(|| bad("ADE does not open this path"))?;
    Ok((folder.into(), path))
}

async fn in_folder<T: Send + 'static>(
    work: impl FnOnce() -> std::io::Result<T> + Send + 'static,
) -> Result<T, Failure> {
    let done = tokio::task::spawn_blocking(work).await;
    done.map_err(|error| anyhow!(error))?.map_err(|error| {
        if error.kind() == ErrorKind::NotFound {
            return Failure(
                StatusCode::NOT_FOUND,
                "this does not exist any more".to_owned(),
            );
        }
        let message = format!("ADE cannot open this: {error}");
        Failure(StatusCode::BAD_REQUEST, message)
    })
}

async fn list_files(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    Query(asked): Query<FilePath>,
) -> Result<Json<Value>, Failure> {
    let (folder, path) = place(&app, &id, &asked.path)?;
    let listing = in_folder(move || files::list(&folder, &path, files::MAX_ENTRIES)).await?;
    Ok(Json(json!(listing)))
}

async fn read_file(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    Query(asked): Query<FilePath>,
) -> Result<Json<Value>, Failure> {
    let (folder, path) = place(&app, &id, &asked.path)?;
    let shown = in_folder(move || files::read(&folder, &path, images::MAX_BYTES as u64)).await?;
    let image = match shown.image {
        Some(content) => app.agents.images.add(content, &asked.path).await?,
        None => None,
    };
    Ok(Json(json!({
        "text": shown.text,
        "bytes": shown.bytes,
        "cut": shown.cut,
        "binary": shown.binary,
        "image": image,
    })))
}

#[derive(Deserialize)]
pub struct Wanted {
    q: String,
}

pub async fn find_files(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    Query(wanted): Query<Wanted>,
) -> Result<Json<Value>, Failure> {
    let (folder, _) = place(&app, &id, "")?;
    let found = find::find(&folder, &wanted.q).await.map_err(|problem| {
        let message = format!("ADE cannot search in this folder: {problem}");
        Failure(StatusCode::BAD_REQUEST, message)
    })?;
    Ok(Json(json!({ "paths": found.paths, "more": found.more })))
}

async fn search_all(
    State(app): State<Arc<App>>,
    Query(wanted): Query<Wanted>,
) -> Result<Json<search::AllSaid>, Failure> {
    Ok(Json(
        search::search_all(&app.store, question(&wanted)?).await?,
    ))
}

fn question(wanted: &Wanted) -> Result<&str, Failure> {
    if wanted.q.chars().count() > search::MAX_QUESTION {
        let message = format!("search for at most {} characters", search::MAX_QUESTION);
        return Err(Failure(StatusCode::BAD_REQUEST, message));
    }
    Ok(&wanted.q)
}

async fn search_text(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    Query(wanted): Query<Wanted>,
) -> Result<Json<Finds>, Failure> {
    let num = app.store.session_num(&id);
    let num = num.ok_or_else(|| not_found("session"))?;
    Ok(Json(
        search::search(&app.store, num, question(&wanted)?).await?,
    ))
}

#[derive(Deserialize)]
struct Before {
    before: Option<i64>,
}

async fn written(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    Query(Before { before }): Query<Before>,
) -> Result<Json<written::AllWritten>, Failure> {
    let num = app.store.session_num(&id);
    let num = num.ok_or_else(|| not_found("session"))?;
    Ok(Json(written::written(&app.store, num, before).await?))
}

// ---- Variables and secrets ----

/// Reads a request that can hold a secret. The error says nothing about what was sent.
pub async fn read_private<T: DeserializeOwned>(body: Body) -> Result<T, Failure> {
    read_private_up_to(body, MAX_VARIABLES_BODY).await
}

pub async fn read_private_up_to<T: DeserializeOwned>(
    body: Body,
    most: usize,
) -> Result<T, Failure> {
    let bad = |message: &str| Failure(StatusCode::BAD_REQUEST, message.to_owned());
    let mut parts = body.into_data_stream();
    let mut json = Zeroizing::new(Vec::new());
    while let Some(part) = parts.next().await {
        let part = part.map_err(|_| bad("the request did not arrive completely"))?;
        if json.len() + part.len() > most {
            let message = "the request is too large".to_owned();
            return Err(Failure(StatusCode::PAYLOAD_TOO_LARGE, message));
        }
        if json.capacity() < json.len() + part.len() {
            // Growing in place would leave a copy behind that nobody wipes.
            let room = (json.len() + part.len()).max(2 * json.capacity());
            let mut larger = Zeroizing::new(Vec::with_capacity(room));
            larger.extend_from_slice(&json);
            json = larger;
        }
        json.extend_from_slice(&part);
    }
    serde_json::from_slice(&json).map_err(|_| bad("ADE cannot read this request"))
}

/// Tells `null` apart from a field that is missing.
fn given<'de, T: Deserialize<'de>, D: Deserializer<'de>>(from: D) -> Result<Option<T>, D::Error> {
    T::deserialize(from).map(Some)
}

/// For an answer that has no place for names.
pub fn refusal(refusal: Refusal) -> Failure {
    match refusal {
        Refusal::Unknown => not_found("variable"),
        Refusal::Bad(message) => Failure(StatusCode::BAD_REQUEST, message),
        Refusal::Exists(_) => {
            let message = "some of these exist already".to_owned();
            Failure(StatusCode::CONFLICT, message)
        }
    }
}

fn saved(result: Result<(), Refusal>) -> Result<Response, Failure> {
    match result {
        Ok(()) => Ok(Json(json!({ "ok": true })).into_response()),
        Err(Refusal::Exists(names)) => {
            let error = "some of these exist already";
            let answer = Json(json!({ "error": error, "names": names }));
            Ok((StatusCode::CONFLICT, answer).into_response())
        }
        Err(other) => Err(refusal(other)),
    }
}

async fn list_variables(State(app): State<Arc<App>>) -> Result<Json<Value>, Failure> {
    let list = app.agents.variables.list().await?;
    Ok(Json(json!({
        "variables": list.variables,
        "projects": variables::projects(&app.store),
        "broken": list.broken,
        "uses": list.uses,
        "programs": app.terminals.programs,
    })))
}

#[derive(Deserialize)]
struct AddVariables {
    variables: Vec<New>,
    #[serde(default)]
    replace: bool,
}

async fn add_variables(State(app): State<Arc<App>>, body: Body) -> Result<Response, Failure> {
    let AddVariables { variables, replace } = read_private(body).await?;
    let projects = variables::projects(&app.store);
    let projects: HashSet<_> = projects.into_iter().map(|project| project.key).collect();
    let store = &app.agents.variables;
    saved(store.save(variables, replace, &projects).await?)
}

/// The commands of terminals that wait for the user, and those that may run again.
async fn runs(State(app): State<Arc<App>>) -> Json<Value> {
    let (waiting, allowed) = app.terminals.list();
    Json(json!({ "runs": waiting, "allowed": allowed }))
}

/// The user takes back that a command may run again.
async fn forget_run(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, Failure> {
    if app.terminals.forget(&id) {
        Ok(Json(json!({ "ok": true })))
    } else {
        Err(not_found("command"))
    }
}

#[derive(Deserialize)]
struct AnswerRun {
    answer: terminal::Answer,
}

async fn answer_run(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    body: Body,
) -> Result<Json<Value>, Failure> {
    let AnswerRun { answer } = read_private(body).await?;
    if app.terminals.answer(&id, answer) {
        Ok(Json(json!({ "ok": true })))
    } else {
        let message = "this is not open any more".to_owned();
        Err(Failure(StatusCode::CONFLICT, message))
    }
}

/// Keys that the app found in a message, before it was sent.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SaveFound {
    #[serde(rename = "in")]
    place: FoundIn,
    secrets: Vec<FoundSecret>,
    all_projects: bool,
    environment: Option<Environment>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum FoundIn {
    Session(String),
    Folder(String),
}

#[derive(Deserialize)]
struct FoundSecret {
    name: String,
    value: Secret,
}

async fn save_found(State(app): State<Arc<App>>, body: Body) -> Result<Response, Failure> {
    let request: SaveFound = read_private(body).await?;
    let (all, environment) = (request.all_projects, request.environment);
    let bad = |message: String| Failure(StatusCode::BAD_REQUEST, message);
    let project = match request.place {
        FoundIn::Folder(folder) => Some(project_of(&folder).map_err(bad)?),
        FoundIn::Session(id) => {
            let sessions = app.store.sessions();
            let sessions = sessions.borrow();
            let entry = sessions.get(&id).ok_or_else(|| not_found("session"))?;
            entry.project_key.clone()
        }
    };
    if project.is_none() && !all {
        return Err(bad(
            "ADE does not know the project of this session".to_owned()
        ));
    }
    let found = request.secrets.into_iter();
    let found = found.map(|secret| (secret.name, secret.value)).collect();
    let variables = &app.agents.variables;
    saved(
        variables
            .save_found(found, project, all, environment)
            .await?,
    )
}

#[derive(Deserialize)]
struct ChangeVariable {
    value: Option<Secret>,
    kind: Option<Kind>,
}

async fn change_variable(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    body: Body,
) -> Result<Response, Failure> {
    let ChangeVariable { value, kind } = read_private(body).await?;
    saved(app.agents.variables.change(id, value, kind).await?)
}

/// The user says that one from a terminal is right.
async fn accept_variable(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
) -> Result<Response, Failure> {
    let accepted = app.agents.variables.accept(id).await?;
    saved(accepted.then_some(()).ok_or(Refusal::Unknown))
}

async fn remove_variable(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
) -> Result<Response, Failure> {
    let removed = app.agents.variables.remove(id).await?;
    saved(if removed {
        Ok(())
    } else {
        Err(Refusal::Unknown)
    })
}

#[derive(Deserialize)]
struct SealFor {
    machine: String,
    /// The same project has another folder there.
    project: Option<String>,
}

#[derive(Deserialize)]
struct SealVariable {
    #[serde(rename = "for")]
    servers: Vec<SealFor>,
}

/// Seals a variable of this server for others. The app then says it to all.
async fn seal_variable(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    body: Body,
) -> Result<Response, Failure> {
    let SealVariable { servers } = read_private(body).await?;
    let different: HashSet<_> = servers.iter().map(|one| &one.machine).collect();
    if servers.len() > MAX_MACHINES || different.len() < servers.len() {
        let message = "Choose each server once".to_owned();
        return Err(Failure(StatusCode::BAD_REQUEST, message));
    }
    let machines: Vec<_> = servers.iter().map(|one| one.machine.as_str()).collect();
    let keys = app.shared.recipients(&machines).await?;
    let to = servers.iter().map(|one| one.project.clone()).zip(keys);
    let sealed = app.agents.variables.seal_for(id.clone(), to.collect());
    let sealed = match sealed.await? {
        Ok(sealed) => sealed,
        Err(refusal) => return saved(Err(refusal)),
    };
    let boxes = servers.into_iter().zip(sealed);
    let boxes: Vec<_> = boxes
        .map(|(one, sealed)| SealedBox {
            id: id.clone(),
            machine: one.machine,
            sealed: Some(write_box(&sealed)),
            label: None,
            since: None,
        })
        .collect();
    Ok(Json(json!({ "boxes": boxes })).into_response())
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum SecretResult {
    Saved,
    Session,
    Declined,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AnswerSecret {
    result: SecretResult,
    value: Option<Secret>,
    #[serde(default)]
    all_projects: bool,
    /// Missing: the one that the agent asked for. `null`: both.
    #[serde(default, deserialize_with = "given")]
    environment: Option<Option<Environment>>,
}

async fn answer_secret(
    State(app): State<Arc<App>>,
    Path((id, row_id)): Path<(String, String)>,
    body: Body,
) -> Result<Json<Value>, Failure> {
    let request: AnswerSecret = read_private(body).await?;
    let asked = match open_row(&app, &id, &row_id).await? {
        Some(store::OwnRow::Secret(asked)) => asked,
        _ => return Err(not_found("request")),
    };
    let environment = request.environment.unwrap_or(Some(asked));
    let value = request.value;
    let value = || {
        let message = "type a value first".to_owned();
        value.ok_or(Failure(StatusCode::BAD_REQUEST, message))
    };
    let answer = match request.result {
        SecretResult::Saved => SecretAnswer::Saved {
            value: value()?,
            all_projects: request.all_projects,
            environment,
        },
        SecretResult::Session => SecretAnswer::Session {
            value: value()?,
            environment,
        },
        SecretResult::Declined => SecretAnswer::Declined,
    };
    answer_row(&app, &id, |reply| Command::Secret {
        row_id,
        answer,
        reply,
    })
    .await
}

#[derive(Deserialize)]
struct AnswerCommand {
    answer: Approval,
    /// Of the changed files that the user saw with the command. Nothing without Git.
    changes: Option<i64>,
}

async fn answer_command(
    State(app): State<Arc<App>>,
    Path((id, row_id)): Path<(String, String)>,
    body: Body,
) -> Result<Json<Value>, Failure> {
    let AnswerCommand { answer, changes } = read_private(body).await?;
    if !matches!(
        open_row(&app, &id, &row_id).await?,
        Some(store::OwnRow::Command)
    ) {
        return Err(not_found("request"));
    }
    if answer != Approval::No {
        changes::refresh(&app.agents, &id).await;
        let session = app.agents.session(&id);
        let now = session.and_then(|session| session.changes);
        if now.map(|now| now.rev) != changes {
            let message =
                "Files have changed since this was shown. Look at them, and then answer again";
            return Err(Failure(StatusCode::BAD_REQUEST, message.to_owned()));
        }
    }
    answer_row(&app, &id, |reply| Command::Approve {
        row_id,
        answer,
        reply,
    })
    .await
}

async fn open_row(app: &App, id: &str, row_id: &str) -> Result<Option<store::OwnRow>, Failure> {
    let num = app.store.session_num(id);
    let num = num.ok_or_else(|| not_found("session"))?;
    let row_id = row_id.to_owned();
    let read = move |conn: &_| store::read_own_row(conn, num, &row_id);
    Ok(app.store.read(read).await?)
}

/// Passes an answer of the user to the session.
async fn answer_row(
    app: &App,
    id: &str,
    command: impl FnOnce(Taken) -> Command,
) -> Result<Json<Value>, Failure> {
    let (reply, taken) = oneshot::channel();
    app.agents.send(id, command(reply))?;
    match taken.await {
        Ok(Ok(())) => Ok(Json(json!({ "ok": true }))),
        Ok(Err(NotTaken::Closed)) => {
            let message = "this is not open any more".to_owned();
            Err(Failure(StatusCode::CONFLICT, message))
        }
        Ok(Err(NotTaken::Bad(message))) => Err(Failure(StatusCode::BAD_REQUEST, message)),
        Err(_) => Err(anyhow!("the server is stopping").into()),
    }
}

// ---- This computer ----

async fn computer(State(app): State<Arc<App>>) -> Result<Json<Value>, Failure> {
    Ok(Json(json!(copies::computer(&app.agents, &app.data).await?)))
}

/// Also for phones.
pub async fn copies_space(State(app): State<Arc<App>>) -> Result<Json<copies::Space>, Failure> {
    // Goes on when the one who asked is gone, so that there is never more than one count.
    let all = Arc::clone(&app);
    let counting = app.tasks.spawn(async move {
        tokio::select! {
            () = all.stop.cancelled() => Err(anyhow!("ADE is stopping")),
            space = all.copies_space.get(&all.agents) => space,
        }
    });
    Ok(Json(counting.await.map_err(|error| anyhow!(error))??))
}

#[derive(Deserialize)]
struct RemoveCopy {
    path: String,
    lose: bool,
}

async fn remove_copy(
    State(app): State<Arc<App>>,
    request: Result<Json<RemoveCopy>, JsonRejection>,
) -> Result<Json<Value>, Failure> {
    let request = request.map_err(|error| Failure(StatusCode::BAD_REQUEST, error.body_text()))?;
    let Json(RemoveCopy { path, lose }) = request;
    // Goes on when the app is gone, so that no half of a copy stays behind.
    let all = Arc::clone(&app);
    let removing = app.tasks.spawn(async move {
        let removed = copies::remove(&all.agents, &path, lose).await;
        all.copies_space.forget();
        removed
    });
    match removing.await.map_err(|error| anyhow!(error))?? {
        Ok(()) => Ok(Json(json!({ "ok": true }))),
        Err(copies::Refusal::Unknown) => Err(not_found("copy")),
        Err(copies::Refusal::No(message)) => Err(Failure(StatusCode::CONFLICT, message)),
    }
}

pub async fn output(
    State(app): State<Arc<App>>,
    Path((id, row_id)): Path<(String, String)>,
) -> Result<Response, Failure> {
    let num = app
        .store
        .session_num(&id)
        .ok_or_else(|| not_found("session"))?;
    let text = match app.agents.thinks(&id, &row_id) {
        Some(text) => text,
        None => app
            .store
            .read(move |conn| store::read_output(conn, num, &row_id))
            .await?
            .ok_or_else(|| not_found("output"))?,
    };
    Ok(([(CONTENT_TYPE, "text/plain; charset=utf-8")], text).into_response())
}

async fn diff() -> Json<Value> {
    let files: Vec<_> = content::bench_diff()
        .into_iter()
        .map(|(path, patch)| json!({ "path": path, "patch": patch }))
        .collect();
    Json(json!({ "files": files }))
}

async fn phones(State(app): State<Arc<App>>) -> Json<Value> {
    let door = app.phone_door.as_ref();
    Json(json!({
        "address": door.map(|door| &door.origin),
        "port": door.map(|door| door.port),
        "phones": app.phones.list(),
    }))
}

async fn phone_code(State(app): State<Arc<App>>) -> Result<Response, Failure> {
    let conflict = |message: &str| Failure(StatusCode::CONFLICT, message.to_owned());
    if app.phone_door.is_none() {
        return Err(conflict("this server has no port for phones"));
    }
    let code = app
        .phones
        .new_code()?
        .ok_or_else(|| conflict("there are 20 phones already. Remove one first"))?;
    Ok(Json(code).into_response())
}

async fn remove_phone(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, Failure> {
    if app.phones.remove(&id).await? {
        Ok(Json(json!({ "ok": true })))
    } else {
        Err(not_found("phone"))
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LoadRequest {
    sessions: Vec<String>,
    updates_per_second: u32,
}

/// Starts a load. A load that already runs is stopped first.
async fn load(
    State(app): State<Arc<App>>,
    Json(request): Json<LoadRequest>,
) -> Result<Json<Value>, Failure> {
    let bad = |message: &str| Failure(StatusCode::BAD_REQUEST, message.to_owned());
    if request.sessions.is_empty() {
        return Err(bad("name at least one session"));
    }
    if !(1..=MAX_UPDATES_PER_SECOND).contains(&request.updates_per_second) {
        return Err(bad("updatesPerSecond must be 1 to 20000"));
    }
    if request
        .sessions
        .iter()
        .any(|id| app.store.session_num(id).is_none())
    {
        return Err(not_found("session"));
    }
    let mut running = app.load.lock().await;
    if let Some(load) = running.take() {
        load.stop(&app.store).await;
    }
    *running = Some(Load::start(
        Arc::clone(&app.store),
        request.sessions,
        request.updates_per_second,
    ));
    Ok(Json(json!({ "ok": true })))
}

async fn stop(State(app): State<Arc<App>>) -> Json<Value> {
    let last_seq = match app.load.lock().await.take() {
        Some(load) => load.stop(&app.store).await,
        None => Default::default(),
    };
    Json(json!({ "lastSeq": last_seq }))
}

async fn drop_sockets(State(app): State<Arc<App>>) -> Json<Value> {
    app.cut_sockets();
    Json(json!({ "ok": true }))
}

async fn memory_use() -> Result<Json<Value>, Failure> {
    let bytes = memory::footprint_bytes().map_err(|error| anyhow!(error))?;
    Ok(Json(json!({ "footprintBytes": bytes })))
}
