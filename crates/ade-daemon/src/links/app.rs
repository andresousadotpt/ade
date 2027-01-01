//! What the app can ask about the links that lead to this server.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use axum::body::Body;
use axum::extract::State;
use axum::routing::{get, post};
use axum::{Json, Router};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::App;
use crate::http::{Failure, read_private};
use crate::shared::right::project_id;

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/links", get(list))
        .route("/links/forget", post(forget))
}

/// A command that runs again without a yes.
#[derive(Serialize, Deserialize, Clone)]
struct Allowed {
    /// The id of the project.
    project: String,
    command: String,
    folder: String,
}

async fn list(State(app): State<Arc<App>>) -> Result<Json<Value>, Failure> {
    let guests = app.shared.guests().await?;
    let projects = app.links.projects().await?;
    let projects: Vec<_> = projects
        .into_iter()
        .map(|(key, name)| json!({ "id": project_id(&key), "name": name }))
        .collect();
    let names = app.links.names().await?;
    let read = |conn: &Connection| {
        let mut uses = HashMap::new();
        let mut all = conn.prepare("SELECT machine, used_at FROM link_uses")?;
        for row in all.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))? {
            let (machine, at): (String, i64) = row?;
            uses.insert(machine, at);
        }
        let mut commands: HashMap<String, Vec<Allowed>> = HashMap::new();
        let sql = "SELECT machine, project, command, folder FROM link_commands ORDER BY command";
        let mut all = conn.prepare(sql)?;
        let rows = all.query_map([], |row| {
            let project: String = row.get(1)?;
            let allowed = Allowed {
                project: project_id(&project),
                command: row.get(2)?,
                folder: row.get(3)?,
            };
            Ok((row.get::<_, String>(0)?, allowed))
        })?;
        for row in rows {
            let (machine, allowed) = row?;
            commands.entry(machine).or_default().push(allowed);
        }
        Ok((uses, commands))
    };
    let (uses, mut commands) = app.store.read(read).await?;
    let links: Vec<_> = guests
        .iter()
        .map(|guest| {
            let right = guest.right.named(&names);
            json!({
                "from": guest.machine,
                "level": right.level,
                "projects": json!(right)["projects"],
                "lastUsed": uses.get(&guest.machine),
                "commands": commands.remove(&guest.machine).unwrap_or_default(),
            })
        })
        .collect();
    Ok(Json(json!({ "links": links, "projects": projects })))
}

#[derive(Deserialize)]
struct Forget {
    from: String,
    #[serde(flatten)]
    allowed: Allowed,
}

async fn forget(State(app): State<Arc<App>>, body: Body) -> Result<Json<Value>, Failure> {
    let Forget { from, allowed } = read_private(body).await?;
    app.links.forget(from, allowed).await?;
    app.shared.changed();
    Ok(Json(json!({ "ok": true })))
}

impl super::Links {
    /// The name of each project here, by its id.
    pub async fn names(&self) -> anyhow::Result<BTreeMap<String, String>> {
        let all = self.projects().await?;
        let keys: Vec<_> = all.into_iter().map(|(key, _)| key).collect();
        let name = |key: &String| (project_id(key), name_among(key, &keys));
        Ok(keys.iter().map(name).collect())
    }

    async fn forget(&self, from: String, allowed: Allowed) -> anyhow::Result<()> {
        let write = move |conn: &Connection| {
            let sql = "SELECT project FROM link_commands
                       WHERE machine = ?1 AND command = ?2 AND folder = ?3";
            let mut all = conn.prepare(sql)?;
            let Allowed {
                project,
                command,
                folder,
            } = &allowed;
            let keys = all.query_map([&from, command, folder], |row| row.get::<_, String>(0))?;
            for key in keys.collect::<rusqlite::Result<Vec<_>>>()? {
                if project_id(&key) == *project {
                    let sql = "DELETE FROM link_commands WHERE machine = ?1 AND project = ?2
                                   AND command = ?3 AND folder = ?4";
                    conn.execute(sql, [&from, &key, command, folder])?;
                }
            }
            Ok(())
        };
        self.store.write(write)?.await?
    }
}

/// The end of the path of a project, as long as it takes so that no other one ends with it.
fn name_among(key: &str, all: &[String]) -> String {
    let parts: Vec<_> = key.split('/').filter(|part| !part.is_empty()).collect();
    let ends = |other: &String, end: &str| {
        let other = other.trim_end_matches('/');
        other == end || other.ends_with(&format!("/{end}"))
    };
    let tails = (0..parts.len()).rev().map(|start| parts[start..].join("/"));
    let mut tails = tails.peekable();
    let first = tails.peek().cloned().unwrap_or_else(|| key.to_owned());
    let only = |tail: &String| all.iter().filter(|other| ends(other, tail)).count() < 2;
    tails.find(only).unwrap_or(first)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_projects_with_one_name_should_be_told_apart() {
        let all = ["/a/web/api", "/b/web/api", "/c/shop"].map(str::to_owned);
        let names = all.clone().map(|key| name_among(&key, &all));
        assert_eq!(names, ["a/web/api", "b/web/api", "shop"]);
    }
}
