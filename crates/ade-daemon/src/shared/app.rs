//! What the app on this computer can ask. Behind the app's token, and not for phones.

use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::header::CONTENT_TYPE;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};

use super::boxes::SealedBox;
use crate::App;
use crate::http::{Failure, read_private};
use crate::lines::Line;
use crate::secret::Secret;

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/shared", get(describe))
        .route("/shared/items", post(set))
        .route("/shared/invite", post(invite))
        .route("/shared/join", post(join))
        .route("/shared/remove", post(remove))
        .route("/shared/leave", post(leave))
        .route("/shared/control", post(control))
}

/// Only for the app on this computer. An app that came in from another machine would keep what it
/// gets here after this server turned it away.
pub fn at_home() -> Router<Arc<App>> {
    Router::new()
        .route("/servers/{machine}/pass", post(pass))
        // This server would sign for it, and could reach others that the other app may not use.
        .route("/shared/variables", post(give_boxes))
}

fn done() -> Json<Value> {
    Json(json!({ "ok": true }))
}

async fn describe(
    State(app): State<Arc<App>>,
    // Only the port for machines has it.
    far: Option<Extension<Arc<Line>>>,
) -> Result<Response, Failure> {
    let json = [(CONTENT_TYPE, "application/json")];
    let names = app.links.names().await?;
    Ok((json, app.shared.describe(far.is_none(), &names).await?).into_response())
}

#[derive(Deserialize)]
struct Set {
    item: String,
    content: Value,
}

async fn set(State(app): State<Arc<App>>, body: Body) -> Result<Json<Value>, Failure> {
    let Set { item, content } = read_private(body).await?;
    let at = app.shared.set(&item, content).await?;
    Ok(Json(json!({ "ok": true, "at": at })))
}

async fn invite(State(app): State<Arc<App>>) -> Result<Json<Value>, Failure> {
    let (invitation, expires_at) = app.shared.invite().await?;
    Ok(Json(
        json!({ "invitation": invitation, "expiresAt": expires_at }),
    ))
}

/// The invitation has a secret in it.
#[derive(Deserialize)]
struct Join {
    invitation: Secret,
    name: String,
    #[serde(default)]
    control: bool,
}

async fn join(State(app): State<Arc<App>>, body: Body) -> Result<Json<Value>, Failure> {
    let Join {
        invitation,
        name,
        control,
    } = read_private(body).await?;
    app.shared.join(&invitation, &name, control).await?;
    Ok(done())
}

#[derive(Deserialize)]
struct Boxes {
    boxes: Vec<SealedBox>,
}

/// The values are sealed, so this server only passes them on.
async fn give_boxes(State(app): State<Arc<App>>, body: Body) -> Result<Json<Value>, Failure> {
    let Boxes { boxes } = read_private(body).await?;
    app.shared.give_boxes(boxes).await?;
    Ok(done())
}

#[derive(Deserialize)]
struct Remove {
    machine: String,
}

async fn remove(State(app): State<Arc<App>>, body: Body) -> Result<Json<Value>, Failure> {
    let Remove { machine } = read_private(body).await?;
    app.shared.remove(&machine).await?;
    Ok(done())
}

async fn leave(State(app): State<Arc<App>>) -> Result<Json<Value>, Failure> {
    app.shared.leave().await?;
    Ok(done())
}

#[derive(Deserialize)]
struct Control {
    machine: String,
    allowed: bool,
}

async fn control(State(app): State<Arc<App>>, body: Body) -> Result<Json<Value>, Failure> {
    let Control { machine, allowed } = read_private(body).await?;
    // Its own task. A request ends with its connection, and a no must count also when the app closes
    // while something else is being saved.
    let shared = Arc::clone(&app.shared);
    let said = tokio::spawn(async move { shared.control(&machine, allowed).await });
    said.await.map_err(anyhow::Error::from)??;
    Ok(done())
}

/// Lets the app in on another server.
async fn pass(
    State(app): State<Arc<App>>,
    Path(machine): Path<String>,
) -> Result<Json<Value>, Failure> {
    let way = app.shared.ask_for_pass(&machine).await?;
    Ok(Json(json!({
        "pass": way.pass,
        "expiresAt": way.expires_at,
        "address": way.address,
    })))
}
