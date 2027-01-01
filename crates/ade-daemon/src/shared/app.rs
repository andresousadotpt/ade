//! What the app on this computer can ask. Behind the app's token, and not for phones.

use std::sync::Arc;

use axum::body::Body;
use axum::extract::State;
use axum::http::header::CONTENT_TYPE;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::App;
use crate::http::{Failure, read_private};
use crate::secret::Secret;

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/shared", get(describe))
        .route("/shared/items", post(set))
        .route("/shared/invite", post(invite))
        .route("/shared/join", post(join))
        .route("/shared/remove", post(remove))
        .route("/shared/leave", post(leave))
}

fn done() -> Json<Value> {
    Json(json!({ "ok": true }))
}

async fn describe(State(app): State<Arc<App>>) -> Result<Response, Failure> {
    let json = [(CONTENT_TYPE, "application/json")];
    Ok((json, app.shared.describe().await?).into_response())
}

#[derive(Deserialize)]
struct Set {
    item: String,
    content: Value,
}

async fn set(State(app): State<Arc<App>>, body: Body) -> Result<Json<Value>, Failure> {
    let Set { item, content } = read_private(body).await?;
    app.shared.set(&item, content).await?;
    Ok(done())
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
}

async fn join(State(app): State<Arc<App>>, body: Body) -> Result<Json<Value>, Failure> {
    let Join { invitation, name } = read_private(body).await?;
    app.shared.join(&invitation, &name).await?;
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
