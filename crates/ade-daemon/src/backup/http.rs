//! What the app asks. Only on its own port: an app that came in from another machine does not get a
//! backup of this one, and does not choose where it goes.

use std::sync::Arc;

use axum::body::Body;
use axum::extract::State;
use axum::http::header::CONTENT_TYPE;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use serde::Deserialize;
use serde_json::{Value, json};

use super::repository::{self, Address};
use super::{Kit, Shown, bad};
use crate::App;
use crate::http::{Failure, read_private, read_private_up_to, refusal};
use crate::shared::saves::Setting;
use crate::variables::New;

/// A backup has at most 20 MB, and the boxes get smaller when they are opened.
const MAX_RESTORED: usize = 40 * 1024 * 1024;

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/backup", get(show))
        .route("/backup/kit", post(set_kit))
        .route("/backup/kit/remove", post(remove_kit))
        .route("/backup/file", post(file))
        .route("/backup/repository", post(set_repository))
        .route("/backup/save", post(save))
        .route("/backup/fetch", post(fetch))
        .route("/backup/restore", post(restore))
}

async fn show(State(app): State<Arc<App>>) -> Result<Json<Shown>, Failure> {
    Ok(Json(super::show(&app).await?))
}

async fn set_kit(State(app): State<Arc<App>>, body: Body) -> Result<Json<Shown>, Failure> {
    let kit: Kit = read_private(body).await?;
    app.backup.set_kit(kit).await?;
    // The other servers seal for it now.
    app.shared.changed();
    show(State(app)).await
}

async fn remove_kit(State(app): State<Arc<App>>) -> Result<Json<Shown>, Failure> {
    app.backup.end().await?;
    app.shared.changed();
    show(State(app)).await
}

async fn file(State(app): State<Arc<App>>) -> Result<Response, Failure> {
    let bytes = super::make_file(&app).await?;
    Ok(([(CONTENT_TYPE, "application/octet-stream")], bytes).into_response())
}

#[derive(Deserialize)]
struct Repository {
    url: Option<String>,
}

async fn set_repository(State(app): State<Arc<App>>, body: Body) -> Result<Json<Shown>, Failure> {
    let Repository { url } = read_private(body).await?;
    super::set_repository(&app, url).await?;
    show(State(app)).await
}

async fn save(State(app): State<Arc<App>>) -> Result<Json<Shown>, Failure> {
    super::save_now(&app).await?;
    show(State(app)).await
}

#[derive(Deserialize)]
struct From {
    url: String,
}

/// The page opens them, because only it has the words.
async fn fetch(State(app): State<Arc<App>>, body: Body) -> Result<Json<Value>, Failure> {
    let From { url } = read_private(body).await?;
    let address = Address::read(&url).map_err(bad)?;
    let _turn = app.backup.turn.lock().await;
    let files = repository::get(&app.backup.data, &address).await;
    let (files, more) = files.map_err(bad)?;
    let files = files.into_iter().map(|(name, data)| {
        let data = BASE64_STANDARD.encode(data);
        json!({ "name": name, "data": data })
    });
    let files: Vec<_> = files.collect();
    Ok(Json(json!({ "files": files, "more": more })))
}

#[derive(Deserialize)]
struct Restore {
    settings: Vec<Setting>,
    variables: Vec<New>,
}

async fn restore(State(app): State<Arc<App>>, body: Body) -> Result<Json<Value>, Failure> {
    let Restore {
        settings,
        variables,
    } = read_private_up_to(body, MAX_RESTORED).await?;
    let restored = async {
        let restored = app.agents.variables.restore(variables).await?;
        restored.map_err(refusal)
    };
    let back = app.shared.restore(settings, restored).await?;
    Ok(Json(json!({
        "settings": back.saved,
        "variables": back.also.saved,
        "kept": { "settings": back.kept, "variables": back.also.kept },
        "refused": { "settings": back.refused, "variables": back.also.refused },
    })))
}
