//! What the app asks. Only on its own port: an app that uses this server from another machine does
//! not get the user's `ssh` through it.

use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Path, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};

use super::tailnet::{self, Tailnet};
use super::{Install, Task};
use crate::App;
use crate::agents::lock;
use crate::http::{Failure, read_private};

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route(
            "/tailnet",
            get(async || Json::<Tailnet>(tailnet::look().await)),
        )
        .route("/installs", post(look))
        .route("/installs/{id}", get(show))
        .route("/installs/{id}/go", post(go))
        .route("/installs/{id}/stop", post(stop))
}

#[derive(Deserialize)]
struct Look {
    host: String,
    machine: Option<String>,
}

async fn look(State(app): State<Arc<App>>, body: Body) -> Result<Json<Install>, Failure> {
    let Look { host, machine } = read_private(body).await?;
    Ok(Json(app.installs.look(&host, machine).await?))
}

async fn show(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
) -> Result<Json<Install>, Failure> {
    let job = app.installs.job(&id)?;
    let shown = lock(&job.shown).clone();
    Ok(Json(shown))
}

#[derive(Deserialize)]
struct Go {
    task: Task,
    #[serde(default)]
    name: String,
    #[serde(default)]
    address: String,
}

async fn go(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    body: Body,
) -> Result<Json<Install>, Failure> {
    let Go {
        task,
        name,
        address,
    } = read_private(body).await?;
    let job = app.installs.job(&id)?;
    app.installs.go(&job, task, &name, &address)?;
    let shown = lock(&job.shown).clone();
    Ok(Json(shown))
}

async fn stop(State(app): State<Arc<App>>, Path(id): Path<String>) -> Result<Json<Value>, Failure> {
    app.installs.close(&id)?;
    Ok(Json(json!({ "ok": true })))
}
