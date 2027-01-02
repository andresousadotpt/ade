//! What the app asks about connected apps.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use anyhow::Error;
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::http::header::{CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_TYPE, REFERRER_POLICY};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::oneshot;

use super::signin::{Brought, Client, check_client};
use super::{
    Account, All, AppRow, MAX_SIGN_INS, New, NewRule, PROJECT_ALL, Place, Problem, Refusal,
    SIGN_IN_TIME, bad, clean_label,
};
use crate::App;
use crate::http::{Failure, read_private_up_to};
use crate::secret::Secret;
use crate::variables::projects;

const MAX_BODY: usize = 2 * 1024 * 1024;
const MAX_PROJECTS: usize = 1_000;
const MAX_AGENTS: usize = 200;
/// Where the browser comes back to.
pub const SIGNED_IN: &str = "/tools/signed-in";

/// Also for the apps of other machines.
pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/tools", get(list).post(add))
        .route("/tools/ask", post(ask))
        .route("/tools/sign-in", post(sign_in))
        .route("/tools/sign-in/{id}", post(finish))
        .route("/tools/sign-in/{id}/cancel", post(cancel))
        .route("/tools/accounts/{id}/renew", post(renew))
        .route("/tools/accounts/{id}/name", post(name))
        .route("/tools/accounts/{id}/projects", post(give))
        .route("/tools/accounts/{id}/agents", post(give_to))
        .route("/tools/accounts/{id}/look", post(look))
        .route("/tools/accounts/{id}/remove", post(remove))
        .route("/tools/apps/{id}/rules", post(rule))
        .route("/tools/apps/{id}/name", post(name_app))
}

/// Only on the computer of the user, where the browser is.
pub fn at_home() -> Router<Arc<App>> {
    Router::new()
        .route("/tools/await", post(wait))
        .route(SIGNED_IN, get(signed_in))
}

/// Anything that is no good answer.
enum Wrong {
    Refusal(Refusal),
    Other(Failure),
}

impl From<Refusal> for Wrong {
    fn from(refusal: Refusal) -> Self {
        Self::Refusal(refusal)
    }
}

impl From<Failure> for Wrong {
    fn from(failure: Failure) -> Self {
        Self::Other(failure)
    }
}

impl From<Error> for Wrong {
    fn from(error: Error) -> Self {
        Self::Other(error.into())
    }
}

impl From<String> for Wrong {
    fn from(words: String) -> Self {
        bad(words).into()
    }
}

impl IntoResponse for Wrong {
    fn into_response(self) -> Response {
        let (status, code, words) = match &self {
            Self::Other(Failure(status, words)) => (*status, "", words.as_str()),
            Self::Refusal(refusal) => match refusal {
                Refusal::Bad(words) => (StatusCode::BAD_REQUEST, "", words.as_str()),
                Refusal::Unknown => (StatusCode::NOT_FOUND, "", "This is not here any more"),
                Refusal::Exists => (
                    StatusCode::CONFLICT,
                    "exists",
                    "This is connected already, with the same sign-in",
                ),
                Refusal::Problem(problem) => said(problem),
            },
        };
        let mut body = json!({ "error": words });
        if !code.is_empty() {
            body["code"] = code.into();
        }
        match &self {
            // What the program printed, and no words of ADE.
            Self::Refusal(Refusal::Problem(Problem::Program(last))) => {
                body["printed"] = last.as_str().into();
            }
            Self::Refusal(Refusal::Problem(Problem::ClientId(server))) => {
                body["server"] = server.as_str().into();
            }
            _ => {}
        }
        (status, Json(body)).into_response()
    }
}

/// A problem in the words of ADE, for the user.
fn said(problem: &Problem) -> (StatusCode, &'static str, &'static str) {
    let (status, code, words) = match problem {
        Problem::SignIn(_) => (403, "sign_in", "This app wants a sign-in"),
        Problem::NoSignIn => (
            422,
            "no_sign_in",
            "This app doesn't say how to sign in with the browser",
        ),
        Problem::ClientId(_) => (
            422,
            "client_id",
            "This app wants to know ADE first. Make a client id there",
        ),
        Problem::Ended => (403, "ended", "The app refused this sign-in"),
        Problem::NoRights(_) => (403, "no_rights", "This sign-in may not do that"),
        Problem::Unreachable => (502, "unreachable", "This address gives no answer"),
        Problem::Certificate => (
            502,
            "certificate",
            "The connection to this address is not safe",
        ),
        Problem::Strange | Problem::Forgotten | Problem::Asks => (
            502,
            "strange",
            "ADE doesn't understand the answer from there",
        ),
        Problem::Broken => (502, "broken", "The app reported a fault of its own"),
        Problem::Busy => (429, "busy", "The app asked ADE to wait. Try again later"),
        Problem::Unsure => (504, "unsure", "The app did not answer in time"),
        Problem::Program(_) => (422, "program", "The program did not start"),
    };
    let status = StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY);
    (status, code, words)
}

async fn read<T: serde::de::DeserializeOwned>(body: Body) -> Result<T, Failure> {
    read_private_up_to(body, MAX_BODY).await
}

// ---- What is there ----

async fn list(State(app): State<Arc<App>>) -> Result<Json<Value>, Wrong> {
    let all = app.agents.connected.all().await?;
    let apps: Vec<_> = all.apps.iter().map(|app| shown_app(&all, app)).collect();
    Ok(Json(json!({
        "apps": apps,
        "projects": projects(&app.store),
        // The address that a sign-in server can want to know.
        "back": back(&app),
    })))
}

fn back(app: &App) -> String {
    format!("http://127.0.0.1:{}{SIGNED_IN}", app.agents.tools.port())
}

fn shown_app(all: &All, app: &AppRow) -> Value {
    struct Shown<'a> {
        rule: super::Rule,
        news: Option<super::News>,
        versions: Vec<(&'a super::Tool, Vec<&'a str>)>,
    }
    let accounts = all.accounts.iter().filter(|account| account.app == app.id);
    let mut tools: BTreeMap<&str, Shown<'_>> = BTreeMap::new();
    let each = { accounts.clone() }
        .flat_map(|account| account.tools.iter().map(|tool| (account.id.as_str(), tool)));
    for (account, tool) in each {
        let (rule, news) = all.rule(app, tool);
        let shown = tools.entry(&tool.name).or_insert_with(|| Shown {
            rule,
            news,
            versions: Vec::new(),
        });
        // Accounts can have different versions of a tool. The careful answer counts for the list.
        if news.is_some() {
            (shown.rule, shown.news) = (rule, news);
        }
        let mut versions = shown.versions.iter_mut();
        match versions.find(|(known, _)| known.print == tool.print) {
            Some((_, accounts)) => accounts.push(account),
            None => shown.versions.push((tool, vec![account])),
        }
    }
    let version = |(tool, accounts): (&super::Tool, Vec<&str>)| {
        json!({
            "title": tool.title,
            "about": tool.about,
            "readsOnly": tool.reads_only,
            "arguments": tool.shown["inputSchema"],
            "print": tool.print,
            "accounts": accounts,
        })
    };
    let tools = tools.into_iter().map(|(name, shown)| {
        json!({
            "name": name,
            "rule": shown.rule,
            "news": shown.news,
            "versions": shown.versions.into_iter().map(version).collect::<Vec<_>>(),
        })
    });
    json!({
        "id": app.id,
        "name": app.name,
        "place": app.place,
        "version": app.about.version,
        "says": app.about.name,
        "addedAt": app.added_at,
        "accounts": accounts.map(|account| shown_account(all, account)).collect::<Vec<_>>(),
        "tools": tools.collect::<Vec<_>>(),
    })
}

fn shown_account(all: &All, account: &Account) -> Value {
    json!({
        "id": account.id,
        "name": account.given_name,
        "how": account.how,
        "fields": account.fields,
        "state": account.state,
        "wants": account.wants,
        "tools": account.tools.len(),
        "leftOut": account.left_out,
        "lookedAt": account.looked_at,
        "usedAt": account.used_at,
        "usedBy": account.used_by.as_ref().map(|(agent, project)| {
            json!({ "agent": agent, "project": project })
        }),
        "agents": account.agents,
        "addedAt": account.added_at,
        "projects": all.projects.get(&account.id).map_or(&[][..], Vec::as_slice),
    })
}

// ---- Connecting ----

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ask {
    place: Place,
}

/// What an app says about itself, before it is connected. Only for an address: a program would
/// start, and the user has to see its command first.
async fn ask(State(app): State<Arc<App>>, body: Body) -> Result<Json<Value>, Wrong> {
    let place = read::<Ask>(body).await?.place.clean()?;
    if matches!(place, Place::Program { .. }) {
        return Err(bad("ADE asks only an address").into());
    }
    // Nothing is saved, so it ends with the request, and with the server.
    let met = app.agents.connected.ask_about(&place).await?;
    Ok(Json(met?))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Add {
    place: Place,
    name: Option<String>,
    given_name: Option<String>,
    #[serde(default)]
    fields: Vec<(String, Secret)>,
}

fn new(place: Place, name: Option<&str>, given_name: Option<&str>) -> Result<New, String> {
    let label = |text: Option<&str>| clean_label(text.unwrap_or_default());
    Ok(New {
        place: place.clean()?,
        name: label(name)?,
        given_name: label(given_name)?,
    })
}

fn made((app, account): (String, String)) -> Json<Value> {
    Json(json!({ "app": app, "account": account }))
}

/// Goes on when the app has gone, so that no program and no half of an account stays behind.
async fn finished<T: Send + 'static>(
    app: &Arc<App>,
    work: impl Future<Output = anyhow::Result<Result<T, Refusal>>> + Send + 'static,
) -> Result<T, Wrong> {
    let done = app.tasks.spawn(work).await.map_err(Error::from)?;
    Ok(done??)
}

async fn add(State(app): State<Arc<App>>, body: Body) -> Result<Response, Wrong> {
    let add: Add = read(body).await?;
    let new = new(add.place, add.name.as_deref(), add.given_name.as_deref())?;
    let connected = Arc::clone(&app.agents.connected);
    let place = new.place.clone();
    let without = add.fields.is_empty();
    let added = finished(&app, async move { connected.add(new, add.fields).await }).await;
    match added {
        Err(Wrong::Refusal(Refusal::Problem(problem @ Problem::SignIn(_)))) => {
            // The dialog shows what the user can do now.
            let found = app.agents.connected.sign_in_place(&place).await;
            let (status, code, words) = said(&problem);
            let words = if without {
                words
            } else {
                "The app refused this sign-in"
            };
            let server = found.as_ref().ok().map(|wanted| wanted.server.gets());
            let body = json!({
                "error": words,
                "code": code,
                "browser": found.is_ok(),
                "server": server,
            });
            Ok((status, Json(body)).into_response())
        }
        added => Ok(made(added?).into_response()),
    }
}

// ---- Signing in with the browser ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SignIn {
    /// Not for an account that gets a new sign-in.
    place: Option<Place>,
    account: Option<String>,
    name: Option<String>,
    given_name: Option<String>,
    client_id: Option<String>,
    client_secret: Option<Secret>,
    /// Who gets the sign-in, as the user saw it when they typed the client.
    server: Option<String>,
    back: String,
    /// Whether it asks for the rights that an agent needed before. Only for an account.
    #[serde(default = "yes")]
    more: bool,
}

fn yes() -> bool {
    true
}

async fn sign_in(State(app): State<Arc<App>>, body: Body) -> Result<Json<Value>, Wrong> {
    let asks: SignIn = read(body).await?;
    if !is_back(&asks.back) {
        return Err(bad("This is no address of ADE").into());
    }
    let place = match (asks.place, &asks.account) {
        (Some(place), None) => place,
        // Taken from the account.
        (None, Some(_)) => Place::Web {
            url: "https://localhost/".to_owned(),
        },
        _ => return Err(bad("Name an app or an account").into()),
    };
    let new = new(place, asks.name.as_deref(), asks.given_name.as_deref())?;
    let client = match asks.client_id.as_deref().map(str::trim) {
        Some(id) if !id.is_empty() => {
            check_client(id, asks.client_secret.as_ref())?;
            Some(Client {
                id: id.to_owned(),
                secret: asks.client_secret,
                typed: true,
            })
        }
        _ => None,
    };
    let connected = &app.agents.connected;
    let renews = asks.account.map(|id| (id, asks.more));
    let started = connected.start_sign_in(new, renews, client, asks.server, asks.back);
    let (id, url, state, server) = started.await??;
    Ok(Json(
        json!({ "id": id, "url": url, "state": state, "server": server }),
    ))
}

/// The sign-in comes back to a server on the computer of the user, and to nothing else.
fn is_back(text: &str) -> bool {
    let port = text
        .strip_prefix("http://127.0.0.1:")
        .and_then(|rest| rest.strip_suffix(SIGNED_IN));
    port.is_some_and(|port| {
        port.bytes().all(|byte| byte.is_ascii_digit()) && port.parse::<u16>().is_ok()
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Finish {
    state: String,
    code: Secret,
    iss: Option<String>,
}

async fn finish(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    body: Body,
) -> Result<Json<Value>, Wrong> {
    let Finish { state, code, iss } = read(body).await?;
    let brought = Brought {
        state,
        code,
        issuer: iss,
    };
    let connected = Arc::clone(&app.agents.connected);
    let work = async move { connected.finish_sign_in(&id, brought).await };
    Ok(made(finished(&app, work).await?))
}

async fn cancel(State(app): State<Arc<App>>, Path(id): Path<String>) -> StatusCode {
    app.agents.connected.cancel_sign_in(&id);
    StatusCode::NO_CONTENT
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Wait {
    state: String,
}

/// What the browser brought. The code in it is worth something only together with the proof, which
/// stays on the server of the sign-in.
pub struct Back {
    code: Option<Secret>,
    iss: Option<String>,
    denied: bool,
}

/// Waits for the browser. Another wait for the same one ends this.
async fn wait(State(app): State<Arc<App>>, body: Body) -> Result<Json<Value>, Wrong> {
    let Wait { state } = read(body).await?;
    if state.len() != 64 || !state.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(bad("This is no sign-in").into());
    }
    let (reply, brought) = oneshot::channel();
    if !app.agents.connected.expect(state, reply) {
        return Err(bad("Too many sign-ins wait already").into());
    }
    match tokio::time::timeout(SIGN_IN_TIME, brought).await {
        Ok(Ok(Back {
            code: Some(code),
            iss,
            ..
        })) => Ok(Json(json!({ "code": code.reveal(), "iss": iss }))),
        Ok(Ok(Back { denied, .. })) => Ok(Json(json!({
            "error": if denied { "denied" } else { "failed" },
        }))),
        _ => Ok(Json(json!({ "error": "over" }))),
    }
}

const PAGE: &str = "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><title>ADE</title>\
    <p>You can close this page and go back to ADE.</p></html>";
const NOT_EXPECTED: &str = "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\">\
    <title>ADE</title><p>ADE doesn't wait for this sign-in. Begin it again in ADE.</p></html>";

/// The browser comes back. It has no token of ADE, so this only takes what somebody waits for, and
/// shows nothing of what it got.
async fn signed_in(
    State(app): State<Arc<App>>,
    Query(mut given): Query<HashMap<String, String>>,
) -> Response {
    let code = given.remove("code").filter(|code| !code.is_empty());
    let code = code.map(Secret::new);
    let back = Back {
        code: code.filter(|_| !given.contains_key("error")),
        iss: given.remove("iss"),
        denied: given
            .get("error")
            .is_some_and(|error| error == "access_denied"),
    };
    let state = given.remove("state").unwrap_or_default();
    let (status, page) = if app.agents.connected.came_back(&state, back) {
        (StatusCode::OK, PAGE)
    } else {
        (StatusCode::NOT_FOUND, NOT_EXPECTED)
    };
    let headers = [
        (CONTENT_TYPE, "text/html; charset=utf-8"),
        (CACHE_CONTROL, "no-store"),
        (REFERRER_POLICY, "no-referrer"),
        (
            CONTENT_SECURITY_POLICY,
            "default-src 'none'; frame-ancestors 'none'",
        ),
    ];
    (status, headers, page).into_response()
}

impl super::Connected {
    /// False when there are too many.
    fn expect(&self, state: String, reply: oneshot::Sender<Back>) -> bool {
        let mut waiting = crate::agents::lock(&self.browsers);
        waiting.retain(|_, reply| !reply.is_closed());
        if waiting.len() >= MAX_SIGN_INS {
            return false;
        }
        waiting.insert(state, reply);
        true
    }

    /// Whether somebody waits for it.
    fn came_back(&self, state: &str, back: Back) -> bool {
        let waits = crate::agents::lock(&self.browsers).remove(state);
        waits.is_some_and(|waits| waits.send(back).is_ok())
    }
}

// ---- Changes ----

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Renew {
    fields: Vec<(String, Secret)>,
}

async fn renew(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    body: Body,
) -> Result<Json<Value>, Wrong> {
    let Renew { fields } = read(body).await?;
    let connected = Arc::clone(&app.agents.connected);
    let work = async move { connected.renew_fields(&id, fields).await };
    match finished(&app, work).await {
        Err(Wrong::Refusal(Refusal::Problem(Problem::SignIn(_)))) => {
            Err(Refusal::Problem(Problem::Ended).into())
        }
        done => Ok(made(done?)),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Name {
    name: String,
}

fn changed(found: bool) -> Result<StatusCode, Wrong> {
    if found {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(Refusal::Unknown.into())
    }
}

async fn name(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    body: Body,
) -> Result<StatusCode, Wrong> {
    let name = clean_label(&read::<Name>(body).await?.name)?;
    changed(app.agents.connected.call_account(&id, name).await?)
}

async fn name_app(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    body: Body,
) -> Result<StatusCode, Wrong> {
    let name = clean_label(&read::<Name>(body).await?.name)?;
    let name = name.ok_or_else(|| "Write a name".to_owned())?;
    changed(app.agents.connected.call_app(&id, name).await?)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Projects {
    projects: Vec<String>,
}

async fn give(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    body: Body,
) -> Result<StatusCode, Wrong> {
    let Projects { projects } = read(body).await?;
    let projects = known_projects(&app, &id, projects).await?;
    let connected = &app.agents.connected;
    changed(connected.give(&id, Some(projects), None).await?)
}

async fn known_projects(
    app: &App,
    id: &str,
    mut projects: Vec<String>,
) -> Result<Vec<String>, Wrong> {
    if projects.len() > MAX_PROJECTS {
        return Err(bad("These are too many projects").into());
    }
    if projects.iter().any(|project| project == PROJECT_ALL) {
        projects = vec![PROJECT_ALL.to_owned()];
    }
    let all = app.agents.connected.all().await?;
    let before = all.projects.get(id).map_or(&[][..], Vec::as_slice);
    let known = crate::variables::projects(&app.store);
    let is_known = |project: &String| {
        project == PROJECT_ALL
            || before.contains(project)
            || known.iter().any(|known| known.key == *project)
    };
    if !projects.iter().all(is_known) {
        return Err(bad("This server doesn't know this project").into());
    }
    Ok(projects)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GiveTo {
    /// `null` for all of them, also those that come later. It has to be there.
    #[serde(deserialize_with = "Option::deserialize")]
    agents: Option<Vec<String>>,
    /// Its projects with the same change, when they are others now.
    projects: Option<Vec<String>>,
}

async fn give_to(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    body: Body,
) -> Result<StatusCode, Wrong> {
    let GiveTo { agents, projects } = read(body).await?;
    if let Some(agents) = &agents {
        if agents.len() > MAX_AGENTS {
            return Err(bad("These are too many agents").into());
        }
        let all = app.agents.connected.all().await?;
        let before = all
            .account(&id)
            .and_then(|(_, account)| account.agents.as_ref());
        let is_known = |agent: &String| {
            before.is_some_and(|before| before.contains(agent))
                || app.agents.program(agent).is_some()
        };
        if !agents.iter().all(is_known) {
            return Err(bad("This server doesn't know this agent").into());
        }
    }
    let projects = match projects {
        Some(projects) => Some(known_projects(&app, &id, projects).await?),
        None => None,
    };
    let connected = &app.agents.connected;
    changed(connected.give(&id, projects, Some(agents)).await?)
}

async fn look(State(app): State<Arc<App>>, Path(id): Path<String>) -> Result<StatusCode, Wrong> {
    let connected = Arc::clone(&app.agents.connected);
    finished(&app, async move { connected.look(&id).await }).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn remove(State(app): State<Arc<App>>, Path(id): Path<String>) -> Result<StatusCode, Wrong> {
    changed(app.agents.connected.remove(&id).await?)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rules {
    rules: Vec<NewRule>,
}

async fn rule(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    body: Body,
) -> Result<StatusCode, Wrong> {
    let Rules { rules } = read(body).await?;
    app.agents.connected.rule(&id, rules).await??;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sign_in_should_come_back_only_to_this_computer() {
        assert!(is_back("http://127.0.0.1:4711/tools/signed-in"));
        for bad in [
            "http://127.0.0.1:4711/tools/signed-in?x",
            "http://127.0.0.1:/tools/signed-in",
            "http://127.0.0.1:+80/tools/signed-in",
            "http://127.0.0.1:80@evil.example/tools/signed-in",
            "http://127.0.0.1:99999/tools/signed-in",
            "https://evil.example/tools/signed-in",
        ] {
            assert!(!is_back(bad), "{bad}");
        }
    }
}
