//! The commands of a project: for each new copy, as buttons, and for the end of a session.
//! `docs/project-commands.md` is the contract.
//!
//! Those of the repository can be from anybody, so none of them runs before the user has allowed
//! exactly this name, command and time.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Result;
use axum::body::Body;
use axum::extract::{Path as Named, Query, State};
use axum::http::StatusCode;
use axum::{Json, Router, routing};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::agents::{Agents, Command, project_of};
use crate::http::{Failure, read_private_up_to};
use crate::setups::print_of;
use crate::store::{self, Work};
use crate::{App, copies, exposed, files, log, project, random_id};

/// Seen from the folder of the project.
const FILE: &str = ".ade/commands.json";
const MAX_FILE: u64 = 64 * 1024;
const MAX_COMMANDS: usize = 30;
const MAX_NAME: usize = 40;
/// A terminal of a Mac takes no longer line before its shell is ready.
const MAX_COMMAND: usize = 1_000;
const MAX_BODY: usize = 16 * 1024;

pub const SCHEMA: &str = "
-- The commands of projects that the user wrote. project is the key of the project, and runs says when.
CREATE TABLE IF NOT EXISTS project_commands (
    num     INTEGER PRIMARY KEY,
    id      TEXT NOT NULL UNIQUE,
    project TEXT NOT NULL,
    name    TEXT NOT NULL,
    command TEXT NOT NULL,
    runs    TEXT NOT NULL
);
-- Those of the files of repositories that the user allowed, by the SHA-256 of all that they say.
CREATE TABLE IF NOT EXISTS allowed_commands (
    project TEXT NOT NULL,
    print   TEXT NOT NULL,
    PRIMARY KEY (project, print)
) WITHOUT ROWID;
";

/// The variable that says where the project itself is, for files that Git doesn't know.
pub const PROJECT: &str = "ADE_PROJECT";

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum When {
    /// The user clicks it.
    #[default]
    Button,
    /// Before the agent of a new copy gets its first message.
    NewCopy,
    /// The user settles a session with a copy.
    Settle,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Written {
    name: String,
    command: String,
    #[serde(default)]
    when: When,
}

#[derive(Debug, Serialize)]
pub struct Known {
    pub id: String,
    pub name: String,
    pub command: String,
    pub when: When,
    /// It is in the file of the repository.
    pub shared: bool,
    pub allowed: bool,
}

#[derive(Debug, Default)]
pub struct Commands {
    pub all: Vec<Known>,
    /// Why the file can't be used.
    pub problem: Option<String>,
}

impl Commands {
    pub fn into_those(self, when: When) -> impl Iterator<Item = Known> {
        self.all.into_iter().filter(move |one| one.when == when)
    }
}

/// Whether a shell would put something of its history into this line, which nobody has seen.
fn reaches_history(line: &str) -> bool {
    let after = line
        .match_indices('!')
        .map(|(at, _)| line[at + 1..].chars().next());
    let is_fine = |next: Option<char>| next.is_none_or(|next| " =(".contains(next));
    line.starts_with('^') || !after.into_iter().all(is_fine)
}

impl Written {
    /// An error is for the user to read.
    fn check(&self) -> Result<(), String> {
        let is_line = |text: &str| !text.trim().is_empty() && !text.chars().any(char::is_control);
        if !is_line(&self.name) || self.name.chars().count() > MAX_NAME {
            return Err(format!(
                "A name is one line with at most {MAX_NAME} characters"
            ));
        }
        if !is_line(&self.command) || self.command.len() > MAX_COMMAND {
            return Err(format!(
                "A command is one line with at most {MAX_COMMAND} bytes"
            ));
        }
        if self.when == When::Button && reaches_history(&self.command) {
            return Err(
                "A button can't have a ! in front of a word, or begin with ^, because a shell puts \
                 an earlier command there"
                    .to_owned(),
            );
        }
        Ok(())
    }

    fn print(&self) -> String {
        print_of(&(&self.name, &self.command, self.when))
    }
}

/// What the file of a project says. An error is for the user to read.
fn read_file(project: &Path) -> Result<Vec<Written>, String> {
    #[derive(Deserialize)]
    struct File {
        commands: Vec<Written>,
    }
    let path = Path::new(FILE);
    if project.join(path).symlink_metadata().is_err() {
        return Ok(Vec::new());
    }
    let content = files::read_whole(project, path, MAX_FILE).ok_or_else(|| {
        format!("ADE can't read {FILE}. It must be a file with at most 64 KiB, and not a link")
    })?;
    let file: File = serde_json::from_slice(&content)
        .map_err(|error| format!("{FILE} has a mistake in line {}", error.line()))?;
    if file.commands.len() > MAX_COMMANDS {
        return Err(format!("{FILE} has more than {MAX_COMMANDS} commands"));
    }
    let mut seen = HashSet::new();
    for (number, command) in (1..).zip(&file.commands) {
        command
            .check()
            .map_err(|problem| format!("{FILE}, command {number}: {problem}"))?;
        if !seen.insert(command.print()) {
            return Err(format!("{FILE} has command {number} twice"));
        }
    }
    Ok(file.commands)
}

/// The commands of a project: first those of its file, and then the user's own.
pub async fn of(agents: &Agents, project: &str) -> Result<Commands> {
    let (key, folder) = (project.to_owned(), PathBuf::from(project));
    let read = agents.store.read(move |conn| {
        let (written, problem) = match read_file(&folder) {
            Ok(written) => (written, None),
            Err(problem) => (Vec::new(), Some(problem)),
        };
        let allowed: HashSet<String> = conn
            .prepare_cached("SELECT print FROM allowed_commands WHERE project = ?1")?
            .query_map([&key], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let mut all: Vec<_> = written
            .into_iter()
            .map(|one| {
                let id = one.print();
                Known {
                    allowed: allowed.contains(&id),
                    id,
                    name: one.name,
                    command: one.command,
                    when: one.when,
                    shared: true,
                }
            })
            .collect();
        all.extend(own(conn, &key)?);
        Ok(Commands { all, problem })
    });
    read.await
}

fn own(conn: &Connection, project: &str) -> Result<Vec<Known>> {
    let mut statement = conn.prepare_cached(
        "SELECT id, name, command, runs FROM project_commands WHERE project = ?1 ORDER BY num",
    )?;
    let rows = statement.query_map([project], |row| {
        let runs: String = row.get(3)?;
        Ok(Known {
            id: row.get(0)?,
            name: row.get(1)?,
            command: row.get(2)?,
            when: serde_json::from_value(runs.into()).unwrap_or_default(),
            shared: false,
            allowed: true,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Starts the commands for the end of a session, if there are any and they did not run yet.
pub async fn clean_up(agents: &Arc<Agents>, session: &str) -> Result<()> {
    let (Some(project), Some(num)) = (
        agents.project_of(session),
        agents.store.session_num(session),
    ) else {
        return Ok(());
    };
    let has_to = agents
        .store
        .read(move |conn| store::has_to_clean(conn, num));
    if !has_to.await? {
        return Ok(());
    }
    let known = of(agents, &project).await?;
    if known.problem.is_some() || known.into_those(When::Settle).next().is_some() {
        agents.send(session, Command::CleanUp)?;
    } else {
        let work = Work {
            cleaned: true,
            ..Work::default()
        };
        drop(agents.store.save(session, work)?);
    }
    Ok(())
}

/// Starts those that the end of the last server cut off, from the start.
pub async fn clean_up_rest(agents: Arc<Agents>) {
    let rest = match agents.store.read(store::read_unclean).await {
        Ok(rest) => rest,
        Err(error) => return log(format_args!("cannot read who has to clean up: {error:#}")),
    };
    for id in rest {
        if let Err(error) = clean_up(&agents, &id).await {
            log(format_args!("{id}: cannot clean up: {error:#}"));
        }
    }
}

/// Where the commands of a session run: the top folder of its copy, or of the project. Nobody looks
/// for it on the disk, because an agent can change what is there. An error is for the user to read.
pub async fn top_of(agents: &Agents, folder: &str, project: &str) -> Result<PathBuf, String> {
    let (folder, project) = (Path::new(folder), Path::new(project));
    if let Some(top) = copies::top_of(agents, folder).await? {
        return Ok(top);
    }
    let top = if folder.starts_with(project) {
        project
    } else {
        folder
    };
    Ok(top.to_owned())
}

pub struct Button {
    pub command: String,
    pub project: String,
    pub top: PathBuf,
}

/// The button of this session with this id. An error is for the user to read.
pub async fn button(agents: &Agents, session: &str, id: &str) -> Result<Button, String> {
    let project = agents.project_of(session);
    let project = project.ok_or("this session has no project")?;
    let known = of(agents, &project).await.map_err(|e| format!("{e:#}"))?;
    let found = known
        .into_those(When::Button)
        .find(|one| one.id == id)
        .ok_or("this command is gone or has changed")?;
    if !found.allowed {
        return Err("allow this command first".to_owned());
    }
    let folder = agents.session(session).and_then(|one| one.folder);
    let folder = folder.ok_or("this session has no folder")?;
    Ok(Button {
        command: found.command,
        top: top_of(agents, &folder, &project).await?,
        project,
    })
}

// ---- For the app ----

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/commands", routing::get(list).post(save))
        .route("/commands/{id}/remove", routing::post(remove))
        .route("/commands/{id}/allow", routing::post(allow))
}

fn bad(problem: impl Into<String>) -> Failure {
    Failure(StatusCode::BAD_REQUEST, problem.into())
}

/// The project of a folder.
fn project_in(folder: &str) -> Result<String, Failure> {
    project_of(folder).map_err(bad)
}

#[derive(Deserialize)]
struct Of {
    folder: Option<String>,
    session: Option<String>,
}

async fn list(
    State(app): State<Arc<App>>,
    Query(of_what): Query<Of>,
) -> Result<Json<Value>, Failure> {
    let project = match (of_what.session, of_what.folder) {
        (Some(id), _) => {
            let project = app.agents.project_of(&id);
            project.ok_or_else(|| bad("this session has no project"))?
        }
        (None, Some(folder)) => project_in(&folder)?,
        (None, None) => return Err(bad("Choose a folder first")),
    };
    let known = of(&app.agents, &project).await?;
    Ok(Json(json!({
        "project": project::name(&project),
        "path": project,
        "commands": known.all,
        "problem": known.problem,
    })))
}

async fn save(State(app): State<Arc<App>>, body: Body) -> Result<Json<Value>, Failure> {
    #[derive(Deserialize)]
    struct Save {
        folder: String,
        id: Option<String>,
        #[serde(flatten)]
        written: Written,
    }
    let Save {
        folder,
        id,
        mut written,
    } = read_private_up_to(body, MAX_BODY).await?;
    let project = project_in(&folder)?;
    written.name = written.name.trim().to_owned();
    written.command = written.command.trim().to_owned();
    written.check().map_err(bad)?;
    // It is saved as it is, and everybody who sees the app can read it.
    let words = format!("{}\n{}", written.name, written.command);
    exposed::check_command(&app.agents, words)
        .await
        .map_err(bad)?;
    let saved = app.store.write(move |conn| {
        let Written {
            name,
            command,
            when,
        } = written;
        let runs = json!(when);
        let runs = runs.as_str();
        if let Some(id) = id {
            let changed = conn.execute(
                "UPDATE project_commands SET name = ?3, command = ?4, runs = ?5
                 WHERE id = ?1 AND project = ?2",
                params![id, project, name, command, runs],
            )?;
            return Ok(if changed == 1 {
                Ok(id)
            } else {
                Err("This command is gone".to_owned())
            });
        }
        if own(conn, &project)?.len() >= MAX_COMMANDS {
            return Ok(Err(format!(
                "There is room for {MAX_COMMANDS} commands. Delete one first"
            )));
        }
        let id = random_id();
        conn.execute(
            "INSERT INTO project_commands (id, project, name, command, runs)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![id, project, name, command, runs],
        )?;
        Ok(Ok(id))
    })?;
    let id = saved.await.map_err(anyhow::Error::from)??.map_err(bad)?;
    Ok(Json(json!({ "id": id })))
}

async fn remove(
    State(app): State<Arc<App>>,
    Named(id): Named<String>,
    body: Body,
) -> Result<Json<Value>, Failure> {
    #[derive(Deserialize)]
    struct Remove {
        folder: String,
    }
    let Remove { folder } = read_private_up_to(body, MAX_BODY).await?;
    let project = project_in(&folder)?;
    let removed = app.store.write(move |conn| {
        let sql = "DELETE FROM project_commands WHERE id = ?1 AND project = ?2";
        Ok(conn.execute(sql, params![id, project])?)
    })?;
    removed.await.map_err(anyhow::Error::from)??;
    Ok(Json(json!({ "ok": true })))
}

async fn allow(
    State(app): State<Arc<App>>,
    Named(id): Named<String>,
    body: Body,
) -> Result<Json<Value>, Failure> {
    #[derive(Deserialize)]
    struct Allow {
        folder: String,
        allow: bool,
    }
    let Allow { folder, allow } = read_private_up_to(body, MAX_BODY).await?;
    let project = project_in(&folder)?;
    let known = of(&app.agents, &project).await?;
    // The id says exactly what the user saw, so a file that has changed since gets no yes.
    if allow && !known.all.iter().any(|one| one.shared && one.id == id) {
        let gone = "The file has changed. Look at its commands again".to_owned();
        return Err(Failure(StatusCode::CONFLICT, gone));
    }
    let saved = app.store.write(move |conn| {
        let sql = if allow {
            "INSERT OR IGNORE INTO allowed_commands (project, print) VALUES (?1, ?2)"
        } else {
            "DELETE FROM allowed_commands WHERE project = ?1 AND print = ?2"
        };
        Ok(conn.execute(sql, params![project, id])?)
    })?;
    saved.await.map_err(anyhow::Error::from)??;
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Result<Vec<Written>, String> {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path().canonicalize().unwrap();
        std::fs::create_dir(folder.join(".ade")).unwrap();
        std::fs::write(folder.join(FILE), text).unwrap();
        read_file(&folder)
    }

    #[test]
    fn a_file_should_be_read_only_as_a_whole() {
        let good = r#"{"commands": [{"name": "Install", "command": "pnpm install",
            "when": "new_copy"}, {"name": "Test", "command": "pnpm test"}]}"#;
        let whens: Vec<_> = read(good).unwrap().iter().map(|one| one.when).collect();
        assert_eq!(whens, [When::NewCopy, When::Button]);
        let fine = r#"{"commands": [{"name": "A", "command": "[ ! -e a ] && [ a != b ]"},
            {"name": "B", "command": "echo !a", "when": "settle"}]}"#;
        assert_eq!(read(fine).unwrap().len(), 2);
        let empty = tempfile::tempdir().unwrap();
        assert_eq!(read_file(empty.path()), Ok(Vec::new()));

        let one = |name: &str, command: &str| {
            json!({ "commands": [{ "name": "Fine", "command": "true" },
                { "name": name, "command": command }] })
            .to_string()
        };
        for bad in [
            "{".to_owned(),
            "[]".to_owned(),
            one("", "true"),
            one("A", " "),
            one("A", "true\nfalse"),
            one("A", "true\u{1b}[2J"),
            one(&"a".repeat(41), "true"),
            one("A", &"a".repeat(1_001)),
            one("Fine", "true"),
            one("A", "echo fine; !touch"),
            one("A", "echo !!"),
            one("A", "^true^false"),
            r#"{"commands": [{"name": "A", "command": "true", "when": "always"}]}"#.to_owned(),
            json!({ "commands": vec![json!({ "name": "A", "command": "true" }); 31] }).to_string(),
            " ".repeat(70_000),
        ] {
            assert!(read(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_link_should_not_be_read() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path().canonicalize().unwrap();
        std::fs::write(folder.join("other.json"), r#"{"commands": []}"#).unwrap();
        std::fs::create_dir(folder.join(".ade")).unwrap();
        std::os::unix::fs::symlink(folder.join("other.json"), folder.join(FILE)).unwrap();
        assert!(read_file(&folder).is_err());
        std::fs::remove_dir_all(folder.join(".ade")).unwrap();
        std::fs::create_dir(folder.join("else")).unwrap();
        std::fs::write(folder.join("else/commands.json"), r#"{"commands": []}"#).unwrap();
        std::os::unix::fs::symlink(folder.join("else"), folder.join(".ade")).unwrap();
        assert!(read_file(&folder).is_err());
    }

    #[test]
    fn a_change_should_need_another_yes() {
        let one = |name: &str, command: &str, when| {
            let (name, command) = (name.to_owned(), command.to_owned());
            Written {
                name,
                command,
                when,
            }
            .print()
        };
        let prints = HashSet::from([
            one("A", "b", When::Button),
            one("A", "b", When::NewCopy),
            one("A", "c", When::Button),
            one("Ab", "", When::Button),
            one("", "Ab", When::Button),
        ]);
        assert_eq!(prints.len(), 5);
    }
}
