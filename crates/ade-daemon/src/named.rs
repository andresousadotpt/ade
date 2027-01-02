//! Models, agents and servers that the user chose with `@` in the composer. `docs/chat.md` is the
//! contract. They only tell the agent whom the user means: what a helper or a link allows stays as
//! it is.

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

use axum::Json;
use axum::extract::{Path as InPath, Query, State};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::App;
use crate::agents;
use crate::describe::{shorten, visible_line};
use crate::helpers::{self, Shown};
use crate::http::{Failure, not_found};
use crate::mcp;
use crate::shared::right::Level;

const MAX_NAMED: usize = 20;
/// Of a name or an id, in characters.
const MAX_TEXT: usize = 200;

/// One of them in a message. Without an agent, it is a server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Named {
    /// What stands in the message, without the `@`.
    pub text: String,
    /// The id of an agent, on its server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// The value of a model of this agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The id of another server. Without one, it is the server of the session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
}

/// Gives back the names of a message with this text, without the id of this server. An error is for the user.
/// What another server has is not asked here: the agent hears it from there.
pub async fn check(
    app: &App,
    session: &str,
    message: &str,
    mut named: Vec<Named>,
) -> Result<Vec<Named>, String> {
    const UNREADABLE: &str = "ADE cannot read a name in this message";
    if named.is_empty() {
        return Ok(named);
    }
    if named.len() > MAX_NAMED {
        return Err(format!(
            "choose at most {MAX_NAMED} models, agents and servers for one message"
        ));
    }
    let own = own(app).await?;
    if !may_name(app, session) {
        return Err(
            "this session works for another one or for a schedule, so it has no helpers".to_owned(),
        );
    }
    // The chat shows only the text, so the agent hears nothing else. And one name has one meaning.
    let mut seen = HashSet::new();
    let is_clear =
        |one: &Named| message.contains(&format!("@{}", one.text)) && seen.insert(one.text.clone());
    if !named.iter().all(is_clear) {
        return Err(UNREADABLE.to_owned());
    }
    for one in &mut named {
        one.server.take_if(|server| *server == own);
        let fits = |text: &String| !text.trim().is_empty() && text.chars().count() <= MAX_TEXT;
        let is_good = |text: &String| fits(text) && visible_line(text) == text.as_str();
        let mut ids = one.agent.iter().chain(&one.model).chain(&one.server);
        // The app and the server don't agree about each hidden character. The agent sees them all.
        let is_word = fits(&one.text) && !one.text.contains(char::is_control);
        if !is_word || !ids.all(is_good) || (one.model.is_some() && one.agent.is_none()) {
            return Err(UNREADABLE.to_owned());
        }
        let gone = |what: &str| Err(format!("{what} is gone. Take @{} out", one.text));
        match (&one.server, &one.agent) {
            (Some(server), _) => {
                let targets = app.shared.targets().await;
                let targets = targets.map_err(|_| "ADE cannot read the links. Try again")?;
                if !targets.iter().any(|target| target.machine == *server) {
                    return gone("The link to this server");
                }
            }
            (None, Some(agent)) => {
                if app.agents.program(agent).is_none() {
                    return gone("This agent");
                }
                if let Some(model) = &one.model {
                    let offers = app.agents.offers(agent).await;
                    let offers = offers.map_err(|_| "ADE cannot read the models. Try again")?;
                    if helpers::with_model("", &offers, model).is_err() {
                        return gone("This model");
                    }
                }
            }
            (None, None) => {}
        }
    }
    Ok(named)
}

async fn own(app: &App) -> Result<String, String> {
    let own = app.shared.id().await;
    own.map_err(|_| "ADE cannot read its settings. Try again".to_owned())
}

/// A helper has nobody to hand work to when it is deep enough, and a schedule works alone.
fn may_name(app: &App, session: &str) -> bool {
    !mcp::is_alone(app, session) && helpers::may_start(&app.agents, session)
}

/// What the agent reads about them, after the message.
pub fn for_agent(named: &[Named]) -> Option<String> {
    if named.is_empty() {
        return None;
    }
    let value = |text: &str| json!(visible_line(text)).to_string();
    let mut text = "ADE adds, for the names with @ in this message: the user chose them from a \
                    list. When the message gives one of them a task, use start_helper with these \
                    values, and do the rest yourself."
        .to_owned();
    for one in named {
        let server = one.server.as_deref();
        let mut values = Vec::new();
        for (name, known) in [
            ("agent", one.agent.as_deref()),
            ("model", one.model.as_deref()),
        ] {
            values.extend(known.map(|known| format!("{name} {}", value(known))));
        }
        match server {
            Some(server) if one.agent.is_none() => values.push(format!(
                "server {}, also for the other tools with a server. start_helper needs an agent \
                 there, from list_agents",
                value(server)
            )),
            Some(server) => values.push(format!("server {}", value(server))),
            None if one.agent.is_none() => {
                values.push("the server that you work on, so leave the server out".to_owned());
            }
            None => {}
        }
        // Another server or the text of an agent can have chosen the name.
        text.push_str(&format!("\n- @{}: {}", value(&one.text), values.join(", ")));
    }
    Some(text)
}

#[derive(Deserialize)]
pub struct Wanted {
    /// Only the agents of this one.
    server: Option<String>,
}

/// Whom the agent of a session can give work to: the agents here, and the servers that a link
/// leads to. The agents of another server take longer, so the app asks for each one alone.
pub async fn offered(
    State(app): State<Arc<App>>,
    InPath(id): InPath<String>,
    Query(wanted): Query<Wanted>,
) -> Result<Json<Value>, Failure> {
    let failed = |problem: String| Failure(StatusCode::BAD_REQUEST, problem);
    let session = app
        .agents
        .session(&id)
        .ok_or_else(|| not_found("session"))?;
    // Somebody else gives the work to the session of a link.
    if !session.live || session.link.is_some() || !may_name(&app, &id) {
        return Ok(Json(json!({ "agents": [], "servers": [] })));
    }
    // A helper works in a copy that Git makes. The other tools of a link need none.
    let has_git = has_git(session.folder.as_deref()).await;
    if let Some(server) = wanted.server {
        if !has_git {
            return Ok(Json(json!({ "agents": [] })));
        }
        let links = app.links.agents_at(&server).await;
        return Ok(Json(json!({ "agents": shown(links.map_err(failed)?) })));
    }
    let asks = app.agents.program(&session.agent);
    let asks = asks.is_some_and(|program| program.ask_mode.is_some());
    let here = match has_git {
        true => helpers::shown(&app.agents, asks || session.guarded).await,
        false => Ok(Vec::new()),
    };
    let own = own(&app).await.map_err(failed)?;
    let mut servers = vec![json!({ "machine": own, "name": "", "agents": false })];
    for target in app.shared.targets().await? {
        servers.push(json!({
            "machine": target.machine,
            "name": name(&target.name),
            "agents": has_git && target.level > Level::Read,
        }));
    }
    let here = shown(here.map_err(failed)?);
    Ok(Json(json!({ "agents": here, "servers": servers })))
}

async fn has_git(folder: Option<&str>) -> bool {
    match folder {
        Some(folder) => matches!(agents::place(Path::new(folder)).await, Ok(Some(_))),
        None => false,
    }
}

fn name(text: &str) -> String {
    shorten(visible_line(text).into_owned(), MAX_TEXT / 2)
}

fn shown(all: Vec<Shown>) -> Vec<Value> {
    let models = |agent: &Shown| -> Vec<Value> {
        let models = agent.models.iter();
        models
            .map(|(value, shown)| json!({ "value": value, "name": name(shown) }))
            .collect()
    };
    all.iter()
        .map(|agent| json!({ "id": agent.id, "name": name(&agent.name), "models": models(agent) }))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_agent_should_hear_which_values_to_use() {
        let one = |text: &str, agent: Option<&str>, model: Option<&str>, server: Option<&str>| {
            let owned = |text: Option<&str>| text.map(str::to_owned);
            Named {
                text: text.to_owned(),
                agent: owned(agent),
                model: owned(model),
                server: owned(server),
            }
        };
        assert_eq!(for_agent(&[]), None);
        let named = [
            one("Flash 4", Some("open"), Some("a/flash\" x"), None),
            one("Codex", Some("codex"), None, Some("b2")),
            one("mac-mini", None, None, Some("b2")),
            one("This Mac", None, None, None),
            one("Two\nlines", Some("x\u{202e}"), None, None),
        ];
        let text = for_agent(&named).unwrap();
        let lines: Vec<_> = text.lines().skip(1).collect();
        assert_eq!(
            lines,
            [
                "- @\"Flash 4\": agent \"open\", model \"a/flash\\\" x\"",
                "- @\"Codex\": agent \"codex\", server \"b2\"",
                "- @\"mac-mini\": server \"b2\", also for the other tools with a server. start_helper \
                 needs an agent there, from list_agents",
                "- @\"This Mac\": the server that you work on, so leave the server out",
                "- @\"Two<U+000A>lines\": agent \"x<U+202E>\"",
            ]
        );
    }
}
