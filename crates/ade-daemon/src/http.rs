//! HTTP requests, and the checks that every request must pass.

use std::sync::Arc;

use anyhow::anyhow;
use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, Query, Request, State, WebSocketUpgrade};
use axum::http::header::{
    ACCESS_CONTROL_ALLOW_HEADERS, ACCESS_CONTROL_ALLOW_METHODS, ACCESS_CONTROL_ALLOW_ORIGIN,
    ACCESS_CONTROL_MAX_AGE, AUTHORIZATION, CONTENT_TYPE, HOST, ORIGIN, VARY,
    X_CONTENT_TYPE_OPTIONS,
};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::{Next, from_fn_with_state};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::agents::{Task, folder_state};
use crate::load::Load;
use crate::options::Chosen;
use crate::store::Work;
use crate::{App, changes, content, log, memory, store, ws};

const ORIGINS: [&str; 2] = ["app://ade", "http://localhost:5173"];
/// Bounds a load to what the writer can surely save in time.
const MAX_UPDATES_PER_SECOND: u32 = 20_000;
/// Larger WebSocket messages end the connection.
pub const MAX_MESSAGE: usize = 1024 * 1024;

pub fn router(app: &Arc<App>) -> Router {
    let mut router = Router::new()
        .route("/health", get(async || Json(json!({ "ok": true }))))
        .route("/agents", get(agents))
        .route("/sessions", get(sessions).post(create_session))
        .route("/agents/{id}/options", get(agent_options))
        .route("/folder", get(folder))
        .route("/sessions/{id}/changes", get(session_changes))
        .route("/sessions/{id}/options", get(session_options))
        .route("/sessions/{id}/settle", post(settle))
        .route("/sessions/{id}/rows", get(rows))
        .route("/sessions/{id}/rows/{row_id}/output", get(output))
        .route("/diff/bench", get(diff))
        .route("/phones", get(phones))
        .route("/phones/code", post(phone_code))
        .route("/phones/{id}/remove", post(remove_phone))
        .route("/ws", get(web_socket));
    if app.bench {
        router = router
            .route("/bench/load", post(load))
            .route("/bench/stop", post(stop))
            .route("/bench/drop", post(drop_sockets))
            .route("/bench/memory", get(memory_use));
    }
    router
        .layer(from_fn_with_state(Arc::clone(app), guard))
        .with_state(Arc::clone(app))
}

/// Refuses requests with a wrong `Host`, `Origin` or token.
async fn guard(State(app): State<Arc<App>>, request: Request, next: Next) -> Response {
    if !host_is_local(request.headers()) {
        return refuse(StatusCode::FORBIDDEN, "wrong host");
    }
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
    } else if is_open(request.uri().path()) || has_token(&app, request.headers()) {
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

/// `/ws` checks the token in its first message, because browsers cannot add a header there.
fn is_open(path: &str) -> bool {
    path == "/health" || path == "/ws"
}

fn host_is_local(headers: &HeaderMap) -> bool {
    let Some(host) = headers.get(HOST).and_then(|host| host.to_str().ok()) else {
        return false;
    };
    let name = match host.rsplit_once(':') {
        Some((name, port)) if port.parse::<u16>().is_ok() => name,
        _ => host,
    };
    name == "127.0.0.1" || name.eq_ignore_ascii_case("localhost")
}

fn has_token(app: &App, headers: &HeaderMap) -> bool {
    headers
        .get(AUTHORIZATION)
        .and_then(|value| value.as_bytes().strip_prefix(b"Bearer "))
        .is_some_and(|token| app.token_matches(token))
}

pub fn refuse(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

/// An error that becomes an HTTP answer.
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

fn not_found(what: &str) -> Failure {
    Failure(StatusCode::NOT_FOUND, format!("unknown {what}"))
}

async fn web_socket(State(app): State<Arc<App>>, upgrade: WebSocketUpgrade) -> Response {
    upgrade
        .max_message_size(MAX_MESSAGE)
        .max_frame_size(MAX_MESSAGE)
        .on_upgrade(move |socket| {
            // Tracked, so that the server can wait for it at the end.
            let tasks = app.tasks.clone();
            tasks.track_future(ws::run(socket, app, None))
        })
}

pub async fn sessions(State(app): State<Arc<App>>) -> Json<Value> {
    Json(json!({ "sessions": app.store.list() }))
}

pub async fn agents(State(app): State<Arc<App>>) -> Json<Value> {
    let agents: Vec<_> = app
        .agents
        .list()
        .map(|(id, name, icon)| json!({ "id": id, "name": name, "icon": icon }))
        .collect();
    Json(json!({ "agents": agents }))
}

#[derive(Deserialize)]
struct NewSession {
    agent: String,
    folder: String,
    text: String,
    #[serde(default)]
    worktree: bool,
    #[serde(default)]
    options: Chosen,
}

async fn create_session(
    State(app): State<Arc<App>>,
    request: Result<Json<NewSession>, JsonRejection>,
) -> Result<Json<Value>, Failure> {
    let bad = |message: String| Failure(StatusCode::BAD_REQUEST, message);
    let Json(request) = request.map_err(|error| bad(error.body_text()))?;
    let task = Task {
        agent: request.agent,
        folder: request.folder,
        text: request.text,
        worktree: request.worktree,
        options: request.options,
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

#[derive(Deserialize)]
struct Folder {
    path: String,
}

async fn folder(Query(folder): Query<Folder>) -> Result<Json<Value>, Failure> {
    let state = folder_state(&folder.path)
        .await
        .map_err(|problem| Failure(StatusCode::BAD_REQUEST, problem))?;
    Ok(Json(json!({
        "git": state.git,
        "branch": state.branch,
        "dirty": state.dirty,
    })))
}

async fn session_changes(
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

async fn agent_options(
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

#[derive(Deserialize)]
struct Settle {
    settled: bool,
}

async fn settle(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    request: Result<Json<Settle>, JsonRejection>,
) -> Result<Json<Value>, Failure> {
    let request = request.map_err(|error| Failure(StatusCode::BAD_REQUEST, error.body_text()))?;
    let settled = request.0.settled;
    if app.store.session_num(&id).is_none() {
        return Err(not_found("session"));
    }
    let work = Work {
        settled: Some(settled),
        ..Work::default()
    };
    let saved = app.store.save(&id, work)?.await;
    saved
        .map_err(|error| anyhow!(error))?
        .map_err(|error| anyhow!(error))?;
    match app.agents.session(&id) {
        Some(session) if session.settled == settled => Ok(Json(json!({ "session": session }))),
        _ => Err(Failure(
            StatusCode::CONFLICT,
            "only a session that is done can be settled".to_owned(),
        )),
    }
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
    let (session, rows) = app
        .store
        .read(move |conn| store::read_rows(conn, num, page.start, limit))
        .await?;
    let seq = session.last_seq;
    Ok(Json(
        json!({ "session": session, "rows": rows, "seq": seq }),
    ))
}

pub async fn output(
    State(app): State<Arc<App>>,
    Path((id, row_id)): Path<(String, String)>,
) -> Result<Response, Failure> {
    let num = app
        .store
        .session_num(&id)
        .ok_or_else(|| not_found("session"))?;
    let text = app
        .store
        .read(move |conn| store::read_output(conn, num, &row_id))
        .await?
        .ok_or_else(|| not_found("output"))?;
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
