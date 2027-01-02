//! What an agent of another server can read here.

use std::path::Path;
use std::sync::Arc;

use serde::Deserialize;

use super::code::looks_secret;
use crate::App;
use crate::describe::visible_line;
use crate::exposed;
use crate::files;
use crate::filter::Filter;
use crate::git::{self, Git};
use crate::log;
use crate::model::{RowBody, Status};
use crate::shared::link::Told;
use crate::store::{Entry, now_ms, read_rows};

/// In characters. The server that asks has the same limit.
pub const MAX_TEXT: usize = 30_000;
const MAX_FILE: u64 = 1024 * 1024;
const MAX_NAMES: usize = 1_000;
const MAX_SESSIONS: usize = 50;
const MAX_ROWS: i64 = 400;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Look {
    pub project: String,
    session: Option<String>,
    path: Option<String>,
    #[serde(default)]
    list: bool,
}

/// `key` is the folder of the project, in which this link may look.
pub async fn look(app: &Arc<App>, key: &str, look: Look) -> Told {
    let text = match (look.session, look.path) {
        (Some(session), _) => {
            let text = without_values(app, messages(app, key, &session).await?).await?;
            return Ok(serde_json::json!({ "text": end_of(&text) }));
        }
        (None, path) if look.list => names(key, path.as_deref().unwrap_or_default()).await?,
        (None, Some(path)) => file(key, &path).await?,
        (None, None) => sessions(app, key).await?,
    };
    // Cut after that, because a part of a value is not found.
    let text = without_values(app, text).await?;
    Ok(serde_json::json!({ "text": start_of(&text) }))
}

/// What ADE knows as a secret never leaves with a look.
pub async fn without_values(app: &App, text: String) -> Result<String, String> {
    let known = exposed::known_for_links(&app.agents)
        .await
        .map_err(|error| {
            log(format_args!("cannot look for values: {error:#}"));
            "That server cannot look for secrets in this text, so it does not give it".to_owned()
        })?;
    let clean = move || {
        let values = known.iter().map(|known| (&*known.name, &*known.value));
        Filter::new(values).clean(&text)
    };
    let clean = tokio::task::spawn_blocking(clean).await;
    clean.map_err(|_| "That server cannot read this text".to_owned())
}

pub fn start_of(text: &str) -> String {
    match text.char_indices().nth(MAX_TEXT) {
        Some((end, _)) => format!("{}\n[The rest is left out]", &text[..end]),
        None => text.to_owned(),
    }
}

/// The end of a chat says how it stands.
pub fn end_of(text: &str) -> String {
    const LEFT_OUT: &str = "[What came before is left out]\n";
    // The other server may have cut it already.
    let text = text.strip_prefix(LEFT_OUT).unwrap_or(text);
    let start = text.char_indices().rev().nth(MAX_TEXT - 1);
    match start {
        Some((start, _)) if start > 0 => {
            format!("{LEFT_OUT}{}", &text[start..])
        }
        _ => text.to_owned(),
    }
}

async fn sessions(app: &App, key: &str) -> Result<String, String> {
    let mut all: Vec<_> = {
        let all = app.store.sessions();
        let all = all.borrow();
        let own = all
            .values()
            .filter(|entry| entry.project_key.as_deref() == Some(key) && !entry.session.side);
        own.map(|entry| entry.session.clone()).collect()
    };
    all.sort_by_key(|session| std::cmp::Reverse(session.updated_at));
    all.truncate(MAX_SESSIONS);
    let titles = all.iter().map(|session| session.title.clone()).collect();
    let titles = exposed::titles_for_link(&app.agents, titles).await?;
    let lines = all.iter().zip(titles).map(|(session, title)| {
        let state = match session.status {
            Status::Running => "running",
            Status::NeedsYou => "waits for the user",
            Status::Done => "done",
        };
        let minutes = (now_ms() - session.updated_at).max(0) / 60_000;
        // Such a title can be a sentence for the agent that reads it.
        let title = match &title {
            _ if session.guarded => "[a title that other people may have written]".into(),
            _ if session.link.is_some() => "[a title from another server]".into(),
            Some(title) => visible_line(title),
            None => "[a title with a secret in it]".into(),
        };
        format!(
            "- {}: {title} ({}, {state}, last used {minutes} min ago)\n",
            session.id, session.agent
        )
    });
    let lines: String = lines.collect();
    if lines.is_empty() {
        return Ok("This project has no session there".to_owned());
    }
    Ok(lines)
}

/// The words of both sides. No output of a command, because it can have anything in it.
async fn messages(app: &App, key: &str, id: &str) -> Result<String, String> {
    let unknown = "That project has no session with this id";
    let num = {
        let sessions = app.store.sessions();
        let sessions = sessions.borrow();
        let entry = sessions.get(id);
        let of_project = |e: &&Entry| e.project_key.as_deref() == Some(key) && !e.session.side;
        let entry = entry.filter(of_project);
        let entry = entry.ok_or(unknown)?;
        // The agent that asks would read it without anybody knowing.
        if entry.session.guarded {
            return Err(
                "This session has text that other people wrote, so ADE does not give it \
                        to another server"
                    .to_owned(),
            );
        }
        entry.num
    };
    let page = app
        .store
        .read(move |conn| read_rows(conn, num, None, MAX_ROWS));
    let page = page.await.map_err(|error| {
        log(format_args!("cannot read a session for a link: {error:#}"));
        "That server cannot read this session".to_owned()
    })?;
    let parts = page.rows.iter().filter_map(|row| match &row.body {
        RowBody::User { text, .. } => Some(format!("User:\n{text}\n\n")),
        RowBody::Text { text, .. } => Some(format!("Agent:\n{text}\n\n")),
        _ => None,
    });
    Ok(parts.collect())
}

/// The files that Git doesn't ignore, without those that look like secrets.
async fn files_of(key: &str, path: &str) -> Result<Vec<String>, String> {
    let failed = |problem: git::Problem| format!("That server cannot list the files: {problem}");
    let path = files::relative(path).ok_or("The path must be inside the project")?;
    let git = Git::new(Path::new(key), git::TIME).await.map_err(failed)?;
    let place = git.place().await.map_err(failed)?;
    if place.is_none_or(|place| place.root != Path::new(key)) {
        return Err("That project has no Git, so ADE gives none of its files".to_owned());
    }
    let args = [
        "ls-files",
        "-z",
        "--cached",
        "--others",
        "--exclude-standard",
        "--deduplicate",
        "--",
    ];
    let wanted = format!(":(top,literal){}", path.display());
    let listed = git.answer(args.into_iter().chain([&*wanted])).await;
    let listed = listed.map_err(failed)?;
    let listed = String::from_utf8_lossy(&listed).into_owned();
    let all = listed.split('\0').filter(|name| !name.is_empty());
    Ok(all
        .filter(|name| !looks_secret(name))
        .map(str::to_owned)
        .collect())
}

async fn names(key: &str, path: &str) -> Result<String, String> {
    let all = files_of(key, path).await?;
    let mut text: String = all
        .iter()
        .take(MAX_NAMES)
        .map(|name| format!("{}\n", visible_line(name)))
        .collect();
    if all.is_empty() {
        text = "There are no files in this folder that ADE gives".to_owned();
    }
    if all.len() > MAX_NAMES {
        text.push_str(&format!("[{} more are left out]", all.len() - MAX_NAMES));
    }
    Ok(text)
}

async fn file(key: &str, path: &str) -> Result<String, String> {
    let no = "ADE gives no such file. It is not there, Git ignores it, it looks like a secret, or \
              it is no text of at most 1 MB";
    if !files_of(key, path).await?.iter().any(|name| name == path) {
        return Err(no.to_owned());
    }
    let (folder, path) = (key.to_owned(), path.to_owned());
    let read = move || files::read_whole(Path::new(&folder), Path::new(&path), MAX_FILE);
    let bytes = tokio::task::spawn_blocking(read).await.ok().flatten();
    let text = bytes.and_then(|bytes| String::from_utf8(bytes).ok());
    Ok(text.ok_or(no)?)
}
