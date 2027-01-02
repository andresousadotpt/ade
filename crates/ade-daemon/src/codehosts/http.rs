//! What the app asks. Only on its own port: no phone, no other computer and no agent gets here.

use std::sync::Arc;

use anyhow::Error;
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};

use super::read::{ItemKind, Mine, NewChange, Page, Place, check_commit, check_project};
use super::send::{Host, Problem, clean_certificate};
use super::{
    Account, AccountState, How, Kind, MAX_CERTIFICATE, Refusal, Target, With, check_token,
    clean_address, clean_name, github, gitlab, programs,
};
use crate::App;
use crate::conversation::{MAX_PROPOSED, MAX_REQUEST_TITLE};
use crate::describe::visible_line;
use crate::http::{Failure, read_private};
use crate::secret::Secret;

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/code/accounts", get(accounts).post(add))
        .route("/code/program", post(program))
        .route("/code/check", post(check))
        .route("/code/accounts/{id}/name", post(name))
        .route("/code/accounts/{id}/renew", post(renew))
        .route("/code/accounts/{id}/remove", post(remove))
        .route("/code/accounts/{id}/projects", get(projects))
        .route("/code/accounts/{id}/items", get(items))
        .route("/code/accounts/{id}/item", get(item))
        .route("/code/accounts/{id}/comments", get(comments))
        .route("/code/accounts/{id}/checks", get(checks))
        .route("/code/accounts/{id}/project", get(project))
        .route("/code/accounts/{id}/change", post(change))
        .route("/code/accounts/{id}/comment", post(comment))
        .merge(super::watch::routes())
}

/// Anything that is no good answer.
pub enum Wrong {
    Code(Problem),
    Other(Failure),
}

impl From<Problem> for Wrong {
    fn from(problem: Problem) -> Self {
        Self::Code(problem)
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

impl From<Refusal> for Wrong {
    fn from(refusal: Refusal) -> Self {
        match refusal {
            Refusal::Problem(problem) => problem.into(),
            Refusal::Bad(words) => bad(&words),
            Refusal::Exists => {
                let words = "This account is here already";
                Failure(StatusCode::CONFLICT, words.to_owned()).into()
            }
            Refusal::Unknown => unknown(),
        }
    }
}

pub fn bad(words: &str) -> Wrong {
    Failure(StatusCode::BAD_REQUEST, words.to_owned()).into()
}

pub fn unknown() -> Wrong {
    Failure(StatusCode::NOT_FOUND, "unknown account".to_owned()).into()
}

impl Problem {
    /// The status, the code for the app, and the words for the user.
    fn said(&self) -> (u16, &'static str, &'static str) {
        match self {
            Problem::Ended => (403, "ended", "The code host refused this sign-in"),
            Problem::NoRights => (403, "no_rights", "The code host doesn't allow this"),
            Problem::NotFound => (
                404,
                "not_found",
                "It is not there, or this account can't see it",
            ),
            Problem::Limited { .. } => (429, "limited", "The code host asked ADE to wait"),
            Problem::Unreachable => (502, "unreachable", "The code host gives no answer"),
            Problem::Certificate => (
                502,
                "certificate",
                "The connection to this address is not safe",
            ),
            Problem::Strange => (
                502,
                "strange",
                "ADE doesn't understand the answer from this address",
            ),
            Problem::Program => (502, "program", "The program of this sign-in is not here"),
            Problem::Refused => (
                422,
                "refused",
                "The code host didn't take it. Nothing was made",
            ),
            Problem::Unsure => (
                502,
                "unsure",
                "ADE sent it and got no answer. Look there before you send it again",
            ),
        }
    }
}

impl Wrong {
    pub fn words(&self) -> String {
        match self {
            Self::Other(failure) => failure.1.clone(),
            Self::Code(problem) => problem.said().2.to_owned(),
        }
    }
}

impl IntoResponse for Wrong {
    fn into_response(self) -> Response {
        let problem = match self {
            Self::Other(failure) => return failure.into_response(),
            Self::Code(problem) => problem,
        };
        let (status, code, words) = problem.said();
        let mut body = json!({ "error": words, "code": code });
        if let Problem::Limited { until } = problem {
            body["until"] = until.into();
        }
        let status = StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY);
        (status, Json(body)).into_response()
    }
}

fn shown(app: &App, account: &Account) -> Value {
    let mut shown = json!(account);
    shown["limitedUntil"] = app.code_hosts.live(&account.id).limited_until().into();
    shown
}

async fn accounts(State(app): State<Arc<App>>) -> Result<Json<Value>, Wrong> {
    let accounts = app.code_hosts.list().await?;
    let accounts: Vec<_> = accounts
        .iter()
        .map(|account| shown(&app, account))
        .collect();
    Ok(Json(json!({ "accounts": accounts })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Wanted {
    kind: Kind,
    address: String,
    how: How,
    token: Option<Secret>,
    certificate: Option<String>,
    /// What the user calls it.
    given_name: Option<String>,
}

impl Wanted {
    fn target(self, app: &App) -> Result<Target, Wrong> {
        let test = app.code_hosts.sender.test;
        let address = clean_address(self.kind, &self.address, test).map_err(|words| bad(&words))?;
        let with = match (self.how, self.token) {
            (How::Token, Some(token)) => {
                check_token(&token).map_err(|words| bad(&words))?;
                With::Token(Arc::new(token))
            }
            (How::Token, None) => return Err(bad("The token is empty")),
            (How::Program, _) => With::Program,
        };
        if self.how == How::Program
            && self.kind == Kind::Gitlab
            && programs::glab_host(&address).is_none()
        {
            return Err(bad("glab knows no address with a path. Use a token"));
        }
        let certificate = match self.certificate.filter(|text| !text.trim().is_empty()) {
            Some(text) => {
                let fits = self.kind == Kind::Gitlab && text.len() <= MAX_CERTIFICATE;
                let clean = fits.then(|| clean_certificate(&text).ok()).flatten();
                let words = "This is no certificate that ADE can read. It needs the PEM text";
                Some(clean.ok_or_else(|| bad(words))?)
            }
            None => None,
        };
        Ok(Target {
            kind: self.kind,
            address,
            // `glab` has its own list.
            certificate: certificate.filter(|_| matches!(with, With::Token(_))),
            with,
            login: None,
        })
    }
}

#[derive(Deserialize)]
struct WantedProgram {
    kind: Kind,
    address: String,
}

/// Whether the user is signed in to the program of this code host.
async fn program(State(app): State<Arc<App>>, body: Body) -> Result<Json<Value>, Wrong> {
    let WantedProgram { kind, address } = read_private(body).await?;
    let wanted = Wanted {
        kind,
        address,
        how: How::Program,
        token: None,
        certificate: None,
        given_name: None,
    };
    let target = wanted.target(&app)?;
    let (state, login) = match app.code_hosts.check(&target).await {
        Ok(about) => ("ready", Some(about.login)),
        Err(Problem::Program) => ("missing", None),
        // `glab` says only in words why it has no answer.
        Err(Problem::Ended) => ("signed_out", None),
        Err(Problem::Unreachable) if kind == Kind::Gitlab => ("signed_out", None),
        Err(problem) => return Err(problem.into()),
    };
    Ok(Json(json!({ "state": state, "login": login })))
}

async fn check(State(app): State<Arc<App>>, body: Body) -> Result<Json<Value>, Wrong> {
    let wanted: Wanted = read_private(body).await?;
    let about = app.code_hosts.check(&wanted.target(&app)?).await?;
    Ok(Json(json!({ "account": about })))
}

async fn add(State(app): State<Arc<App>>, body: Body) -> Result<Json<Value>, Wrong> {
    let wanted: Wanted = read_private(body).await?;
    let name = clean_name(wanted.given_name.as_deref().unwrap_or_default());
    let name = name.map_err(|words| bad(&words))?;
    let account = app.code_hosts.add(wanted.target(&app)?, name).await??;
    Ok(Json(json!({ "account": shown(&app, &account) })))
}

#[derive(Deserialize)]
struct Name {
    name: String,
}

async fn name(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    body: Body,
) -> Result<Json<Value>, Wrong> {
    let Name { name } = read_private(body).await?;
    let name = clean_name(&name).map_err(|words| bad(&words))?;
    match app.code_hosts.call(&id, name).await? {
        true => Ok(Json(json!({ "ok": true }))),
        false => Err(unknown()),
    }
}

#[derive(Deserialize)]
struct Renew {
    token: Secret,
}

async fn renew(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    body: Body,
) -> Result<Json<Value>, Wrong> {
    let Renew { token } = read_private(body).await?;
    check_token(&token).map_err(|words| bad(&words))?;
    let account = app.code_hosts.renew(&id, token).await??;
    Ok(Json(json!({ "account": shown(&app, &account) })))
}

async fn remove(State(app): State<Arc<App>>, Path(id): Path<String>) -> Result<Json<Value>, Wrong> {
    match app.code_hosts.remove(&id).await? {
        true => Ok(Json(json!({ "ok": true }))),
        false => Err(unknown()),
    }
}

// ---- Reading ----

/// Asks a code host for an account, and notes when it refuses the sign-in or asks to wait.
pub async fn ask<T>(
    app: &App,
    id: &str,
    work: impl AsyncFnOnce(&Host<'_>, &Account) -> Result<T, Problem>,
) -> Result<T, Wrong> {
    let hosts = &app.code_hosts;
    // First, so that it belongs to this token or to an older one.
    let live = hosts.live(id);
    let Some((account, target)) = hosts.target(id).await? else {
        hosts.forget(id);
        return Err(unknown());
    };
    let Some(target) = target else {
        // Sealed with a key that is gone.
        hosts.note(&account, &live, AccountState::Ended).await?;
        return Err(Problem::Ended.into());
    };
    if account.state == AccountState::Ended && account.how == How::Token {
        return Err(Problem::Ended.into());
    }
    let was_limited = live.limited_until();
    let result = work(&hosts.sender.to(&target, &live), &account).await;
    match &result {
        Err(Problem::Ended) => hosts.note(&account, &live, AccountState::Ended).await?,
        // The user signed in to the program again.
        Ok(_) => hosts.note(&account, &live, AccountState::Ok).await?,
        _ => {}
    }
    if live.limited_until() != was_limited {
        hosts.changed();
    }
    Ok(result?)
}

fn page_of<T: serde::Serialize>(name: &str, page: Page<T>) -> Json<Value> {
    Json(json!({ name: page.all, "next": page.next }))
}

fn first() -> String {
    "1".to_owned()
}

#[derive(Deserialize)]
struct Projects {
    #[serde(default = "first")]
    page: String,
}

async fn projects(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    Query(asked): Query<Projects>,
) -> Result<Json<Value>, Wrong> {
    let page = ask(&app, &id, async |host, _| match host.target.kind {
        Kind::Github => github::projects(host, &asked.page).await,
        Kind::Gitlab => gitlab::projects(host, &asked.page).await,
    });
    Ok(page_of("projects", page.await?))
}

pub fn good_project(kind: Kind, path: &str) -> Result<(), Problem> {
    let parts = path.split('/').count();
    let fits = check_project(path) && (kind == Kind::Gitlab || parts == 2);
    if fits { Ok(()) } else { Err(Problem::NotFound) }
}

#[derive(Deserialize)]
struct Items {
    list: Option<Mine>,
    project: Option<String>,
    kind: Option<ItemKind>,
    #[serde(default = "first")]
    page: String,
}

async fn items(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    Query(asked): Query<Items>,
) -> Result<Json<Value>, Wrong> {
    let page = match (asked.list, &asked.project, asked.kind) {
        (Some(mine), None, None) => {
            ask(&app, &id, async |host, account| match host.target.kind {
                Kind::Github => github::mine(host, mine, &asked.page).await,
                Kind::Gitlab => gitlab::mine(host, &account.login, mine, &asked.page).await,
            })
            .await?
        }
        (None, Some(project), Some(kind)) => {
            ask(&app, &id, async |host, _| {
                good_project(host.target.kind, project)?;
                match host.target.kind {
                    Kind::Github => github::items(host, project, kind, &asked.page).await,
                    Kind::Gitlab => gitlab::items(host, project, kind, &asked.page).await,
                }
            })
            .await?
        }
        _ => return Err(bad("Give a list, or a project and a kind")),
    };
    Ok(page_of("items", page))
}

#[derive(Deserialize)]
struct One {
    project: String,
    kind: ItemKind,
    number: u64,
    #[serde(default = "first")]
    page: String,
}

impl One {
    fn place(&self, kind: Kind) -> Result<Place<'_>, Problem> {
        good_project(kind, &self.project)?;
        Ok(Place {
            project: &self.project,
            kind: self.kind,
            number: self.number,
        })
    }
}

async fn item(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    Query(asked): Query<One>,
) -> Result<Json<Value>, Wrong> {
    let detail = ask(&app, &id, async |host, _| {
        let place = asked.place(host.target.kind)?;
        match host.target.kind {
            Kind::Github => github::detail(host, &place).await,
            Kind::Gitlab => gitlab::detail(host, &place).await,
        }
    });
    Ok(Json(json!({ "item": detail.await? })))
}

async fn comments(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    Query(asked): Query<One>,
) -> Result<Json<Value>, Wrong> {
    let page = ask(&app, &id, async |host, _| {
        let place = asked.place(host.target.kind)?;
        match host.target.kind {
            Kind::Github => github::comments(host, &place, &asked.page, None).await,
            Kind::Gitlab => gitlab::comments(host, &place, &asked.page).await,
        }
    });
    Ok(page_of("comments", page.await?))
}

#[derive(Deserialize)]
struct Checks {
    project: String,
    number: u64,
    /// Only GitHub needs it.
    #[serde(default)]
    commit: String,
}

async fn checks(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    Query(asked): Query<Checks>,
) -> Result<Json<Value>, Wrong> {
    let (all, partly) = ask(&app, &id, async |host, _| {
        good_project(host.target.kind, &asked.project)?;
        match host.target.kind {
            Kind::Github if !check_commit(&asked.commit) => Err(Problem::NotFound),
            Kind::Github => github::checks(host, &asked.project, &asked.commit).await,
            Kind::Gitlab => gitlab::checks(host, &asked.project, asked.number).await,
        }
    })
    .await?;
    Ok(Json(json!({ "checks": all, "partly": partly })))
}

// ---- Writing ----

#[derive(Deserialize)]
struct OneProject {
    project: String,
}

async fn project(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    Query(asked): Query<OneProject>,
) -> Result<Json<Value>, Wrong> {
    let project = ask(&app, &id, async |host, _| {
        good_project(host.target.kind, &asked.project)?;
        match host.target.kind {
            Kind::Github => github::project(host, &asked.project).await,
            Kind::Gitlab => gitlab::one_project(host, &asked.project).await,
        }
    });
    Ok(Json(json!({ "project": project.await? })))
}

/// What came back can't be read, and something was made.
fn made<T>(result: Result<T, Problem>) -> Result<T, Problem> {
    result.map_err(|problem| match problem {
        Problem::Strange => Problem::Unsure,
        other => other,
    })
}

/// A text that goes out as it is. GitLab runs some lines of it.
async fn check_text(app: &App, id: &str, text: &mut String) -> Result<(), Wrong> {
    // A single one of these could make a command of what is none here.
    *text = text.replace("\r\n", "\n").replace('\r', "\n");
    if text.chars().count() > MAX_PROPOSED {
        return Err(bad("This text is too long"));
    }
    let accounts = app.code_hosts.list().await?;
    let account = accounts.iter().find(|account| account.id == id);
    let is_gitlab = account.is_some_and(|account| account.kind == Kind::Gitlab);
    match gitlab::command_in(text).filter(|_| is_gitlab) {
        Some(line) => Err(bad(&format!(
            "GitLab would run this line as a command: {}. Change it first",
            visible_line(line)
        ))),
        None => Ok(()),
    }
}

async fn change(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    body: Body,
) -> Result<Json<Value>, Wrong> {
    let mut new: NewChange = read_private(body).await?;
    new.title = new.title.trim().to_owned();
    let is_line = |text: &str| !text.trim().is_empty() && !text.contains(char::is_control);
    if !is_line(&new.title) || new.title.chars().count() > MAX_REQUEST_TITLE {
        return Err(bad("Write a title with at most 255 letters"));
    }
    if !is_line(&new.from) || !is_line(&new.to) || new.from == new.to {
        return Err(bad("Choose two branches"));
    }
    check_text(&app, &id, &mut new.text).await?;
    let item = ask(&app, &id, async |host, _| {
        good_project(host.target.kind, &new.project)?;
        made(match host.target.kind {
            Kind::Github => github::create(host, &new).await,
            Kind::Gitlab => gitlab::create(host, &new).await,
        })
    });
    Ok(Json(json!({ "item": item.await? })))
}

#[derive(Deserialize)]
struct NewComment {
    project: String,
    kind: ItemKind,
    number: u64,
    /// The `thread` of the comment that this answers.
    thread: Option<String>,
    text: String,
}

async fn comment(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    body: Body,
) -> Result<Json<Value>, Wrong> {
    let mut new: NewComment = read_private(body).await?;
    if new.text.trim().is_empty() {
        return Err(bad("Write a text first"));
    }
    let is_thread = |thread: &str| {
        let fits = |byte: u8| byte.is_ascii_alphanumeric();
        !thread.is_empty() && thread.len() <= 100 && thread.bytes().all(fits)
    };
    let thread = new.thread.as_deref();
    if thread.is_some_and(|thread| !is_thread(thread)) {
        return Err(bad("ADE doesn't know this comment"));
    }
    check_text(&app, &id, &mut new.text).await?;
    let comment = ask(&app, &id, async |host, _| {
        good_project(host.target.kind, &new.project)?;
        let place = Place {
            project: &new.project,
            kind: new.kind,
            number: new.number,
        };
        made(match host.target.kind {
            Kind::Github => github::write(host, &place, thread, &new.text).await,
            Kind::Gitlab => gitlab::write(host, &place, thread, &new.text).await,
        })
    });
    Ok(Json(json!({ "comment": comment.await? })))
}
