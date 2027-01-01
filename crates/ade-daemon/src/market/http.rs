//! What the app asks about the marketplace. Also the apps of other machines, and never a phone.

use std::sync::Arc;

use anyhow::Result;
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::http::header::CONTENT_TYPE;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};

use super::install::Refusal;
use super::logos::Known;
use super::{Trouble, What};
use crate::App;
use crate::http::{Failure, read_private_up_to, refuse};

const MAX_BODY: usize = 64 * 1024;
const MAX_WORDS: usize = 100;

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/market/agents", get(agents))
        .route("/market/apps", get(apps))
        .route("/market/logo", get(logo))
        .route("/market/look", post(look))
        .route("/market/search", post(search))
        .route("/market/agents/{id}/install", post(install))
        .route("/market/agents/{id}/stop", post(stop))
        .route("/market/agents/{id}/remove", post(remove))
}

async fn agents(State(app): State<Arc<App>>) -> Result<Json<Value>, Failure> {
    Ok(Json(app.market.agents_page().await?))
}

async fn apps(State(app): State<Arc<App>>) -> Result<Json<Value>, Failure> {
    Ok(Json(app.market.apps_page().await?))
}

#[derive(Deserialize)]
struct Of {
    app: String,
}

/// The picture of who made an app that was found, or that there is none.
async fn logo(State(app): State<Arc<App>>, Query(of): Query<Of>) -> Result<Response, Failure> {
    Ok(match app.market.logo(&of.app).await? {
        Known::Picture(logo) => ([(CONTENT_TYPE, logo.kind)], logo.bytes).into_response(),
        Known::None => StatusCode::NO_CONTENT.into_response(),
        Known::Nothing => StatusCode::SERVICE_UNAVAILABLE.into_response(),
    })
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Look {
    List {
        what: What,
        #[serde(default)]
        force: bool,
    },
    /// One app, by its name in the registry.
    App { app: String },
}

/// Answers when the look is done. What came of it is in the list.
async fn look(State(app): State<Arc<App>>, body: Body) -> Result<Json<Value>, Failure> {
    match read_private_up_to(body, MAX_BODY).await? {
        Look::List { what, force } => app.market.look(what, force).await?,
        Look::App { app: id } => app.market.look_at_app(id).await?,
    }
    Ok(Json(json!({})))
}

#[derive(Deserialize)]
struct Search {
    text: String,
}

async fn search(State(app): State<Arc<App>>, body: Body) -> Result<Response, Failure> {
    let Search { text } = read_private_up_to(body, MAX_BODY).await?;
    let text = text.trim();
    if text.is_empty() || text.chars().count() > MAX_WORDS {
        let words = "Write up to 100 letters to search for";
        return Ok(refuse(StatusCode::BAD_REQUEST, words));
    }
    Ok(match app.market.search(text).await? {
        Ok(names) => Json(json!({ "names": names })).into_response(),
        Err(trouble) => {
            let words = match trouble {
                Trouble::Unreachable => "The registry gives no answer",
                Trouble::Busy => "The registry is busy. Try again later",
                Trouble::Strange | Trouble::Fewer => "ADE can't read the answer of the registry",
            };
            refuse(StatusCode::BAD_GATEWAY, words)
        }
    })
}

fn answer(done: Result<(), Refusal>) -> Response {
    let (status, code, words) = match done {
        Ok(()) => return Json(json!({})).into_response(),
        Err(Refusal::Unknown) => (StatusCode::NOT_FOUND, "", "This is not here any more"),
        Err(Refusal::Changed) => (
            StatusCode::CONFLICT,
            "changed",
            "The registry has something else now. Look at it again",
        ),
        Err(Refusal::No(words)) => (StatusCode::CONFLICT, "", words),
    };
    let mut body = json!({ "error": words });
    if !code.is_empty() {
        body["code"] = code.into();
    }
    (status, Json(body)).into_response()
}

#[derive(Deserialize)]
struct Install {
    print: String,
}

async fn install(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    body: Body,
) -> Result<Response, Failure> {
    let Install { print } = read_private_up_to(body, MAX_BODY).await?;
    Ok(answer(app.market.install(&id, &print).await?))
}

async fn stop(State(app): State<Arc<App>>, Path(id): Path<String>) -> Json<Value> {
    app.market.stop(&id);
    Json(json!({}))
}

async fn remove(State(app): State<Arc<App>>, Path(id): Path<String>) -> Result<Response, Failure> {
    Ok(answer(app.market.remove(&id).await?))
}
