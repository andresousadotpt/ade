//! Saved ways to start a session. `docs/setups.md` is the contract.

use std::collections::BTreeSet;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Path as Named, Query, State};
use axum::http::StatusCode;
use axum::{Json, Router, routing};
use ring::digest;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::App;
use crate::agents::{Agents, EDITS_NEED_ASKING, check_folder};
use crate::connected::Who;
use crate::describe::visible_line;
use crate::http::{Failure, Folder, read_private_up_to};
use crate::model::{Begun, Environment, Permission};
use crate::options::{self, Chosen};
use crate::{exposed, project, projects, random_id, store};

/// The start of the name of its item in the shared settings.
pub const SETUP: &str = "setup/";
const MAX_SETUPS: usize = 200;
const MAX_NAME: usize = 80;
/// Of everything that is only a name or a path.
const MAX_WORD: usize = 1_000;
const MAX_TEXT: usize = 20_000;
const MAX_LIST: usize = 50;
/// A setup with everything around it.
pub const MAX_BODY: usize = 128 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Setup {
    pub name: String,
    server: Option<OnServer>,
    project: Project,
    agent: NamedAgent,
    pub options: Chosen,
    /// For people.
    model: Option<String>,
    worktree: bool,
    pub permission: Permission,
    pub text: String,
    /// Nothing for all that the project may use.
    apps: Option<Vec<SetupApp>>,
    variables: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct OnServer {
    machine: String,
    name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Project {
    name: String,
    /// The folder on `machine`.
    path: String,
    machine: String,
    /// The first commits. Another server finds its folder by them.
    roots: Vec<String>,
    /// The folder in the project. Empty for the top.
    inside: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct NamedAgent {
    id: String,
    name: String,
}

/// An account of a connected app. Its id is only known to the server that made it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetupApp {
    pub id: String,
    pub app: String,
    pub account: Option<String>,
    /// The SHA-256 of the address or the command.
    pub place: String,
}

/// What a setup is on this server.
#[derive(Debug, Serialize)]
pub struct Found {
    pub folder: Option<String>,
    pub agent: Option<String>,
    /// The accounts here, and what they are called here.
    pub apps: Option<Vec<String>>,
    #[serde(rename = "appNames")]
    app_names: Option<Vec<String>>,
    pub missing: Vec<Missing>,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Missing {
    what: What,
    /// For people to read.
    pub words: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum What {
    Project,
    Agent,
    Model,
    App,
    Variable,
}

fn missing(what: What, words: impl Into<String>) -> Missing {
    let words = words.into();
    Missing { what, words }
}

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/setups", routing::get(list).post(save))
        .route("/setups/about", routing::post(about))
        .route("/setups/check", routing::post(check))
        .route("/setups/choices", routing::get(choices))
        .route("/setups/{id}/remove", routing::post(remove))
}

fn bad(problem: impl Into<String>) -> Failure {
    Failure(StatusCode::BAD_REQUEST, problem.into())
}

fn is_id(id: &str) -> bool {
    (8..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

impl Setup {
    /// All of its texts but the first message.
    fn names(&self) -> Vec<&String> {
        let words = [
            &self.name,
            &self.project.name,
            &self.project.path,
            &self.project.machine,
            &self.project.inside,
            &self.agent.id,
            &self.agent.name,
        ];
        let more = self.server.iter().flat_map(|s| [&s.machine, &s.name]);
        let chosen = self.options.iter().flat_map(|(id, value)| [id, value]);
        let apps = self.apps.iter().flatten();
        let apps = apps.flat_map(|app| [Some(&app.id), Some(&app.app), app.account.as_ref()]);
        let rest = self.model.iter().chain(&self.project.roots);
        let rest = rest.chain(&self.variables).chain(apps.flatten());
        words
            .into_iter()
            .chain(more)
            .chain(chosen)
            .chain(rest)
            .collect()
    }

    fn words(&self) -> Vec<&str> {
        let names = self.names().into_iter().map(String::as_str);
        names.chain([self.text.as_str()]).collect()
    }

    /// Whatever a server of the group may have written.
    pub fn is_sound(&self) -> bool {
        let name = self.name.trim();
        !name.is_empty()
            && name.chars().count() <= MAX_NAME
            && self.text.chars().count() <= MAX_TEXT
            && !self.text.contains('\0')
            && self
                .names()
                .iter()
                .all(|word| word.len() <= MAX_WORD && !word.contains('\0'))
            && self.apps.as_ref().is_none_or(|apps| {
                let is_print = |app: &SetupApp| {
                    app.place.len() == 64 && app.place.bytes().all(|b| b.is_ascii_hexdigit())
                };
                apps.len() <= MAX_LIST && apps.iter().all(is_print)
            })
            && [
                self.variables.len(),
                self.options.len(),
                self.project.roots.len(),
            ]
            .iter()
            .all(|count| *count <= MAX_LIST)
    }
}

pub async fn list(State(app): State<Arc<App>>) -> Result<Json<Value>, Failure> {
    let mut setups: Vec<(String, Value)> = Vec::new();
    let mut items = app.shared.items_of(SETUP).await?;
    // Those of this server and the newest first, so that another one can't fill the list.
    let own = app.shared.id().await?;
    items.sort_by_key(|item| (item.by != own, std::cmp::Reverse(item.at)));
    for item in items {
        let Some(id) = item.name.strip_prefix(SETUP).filter(|id| is_id(id)) else {
            continue;
        };
        let setup: Option<Setup> = serde_json::from_value(item.content).ok();
        let Some(setup) = setup.filter(Setup::is_sound) else {
            continue;
        };
        let name = setup.name.to_lowercase();
        let mut shown = json!(setup);
        shown["id"] = id.into();
        shown["by"] = item.by.into();
        shown["at"] = item.at.into();
        setups.push((name, shown));
        if setups.len() == MAX_SETUPS {
            break;
        }
    }
    setups.sort_by(|(a, one), (b, other)| {
        let id = |setup: &Value| setup["id"].as_str().map(str::to_owned);
        a.cmp(b).then_with(|| id(one).cmp(&id(other)))
    });
    let setups: Vec<_> = setups.into_iter().map(|(_, setup)| setup).collect();
    Ok(Json(json!({ "setups": setups })))
}

async fn save(State(app): State<Arc<App>>, body: Body) -> Result<Json<Value>, Failure> {
    #[derive(Deserialize)]
    struct Save {
        id: Option<String>,
        setup: Setup,
    }
    let Save { id, mut setup } = read_private_up_to(body, MAX_BODY).await?;
    setup.name = visible_line(setup.name.trim()).into_owned();
    if setup.name.is_empty() || setup.name.chars().count() > MAX_NAME {
        return Err(bad(format!("Write a name with at most {MAX_NAME} letters")));
    }
    if setup.text.chars().count() > MAX_TEXT {
        return Err(bad("The first message is too long for a setup"));
    }
    if !setup.is_sound() {
        return Err(bad("ADE cannot save this setup"));
    }
    // What is a secret here must not go to the other servers.
    exposed::check_for_all(&app.agents, setup.words().join("\n"))
        .await
        .map_err(bad)?;
    let known = app.shared.items_of(SETUP).await?;
    // Another server of the group can't take the room of this one.
    let own = app.shared.id().await?;
    let count = known.iter().filter(|item| item.by == own).count();
    let id = match id {
        Some(id) => {
            let name = format!("{SETUP}{id}");
            if !is_id(&id) || !known.iter().any(|item| item.name == name) {
                return Err(bad("This setup is gone"));
            }
            id
        }
        None if count >= MAX_SETUPS => {
            return Err(bad(format!(
                "There is room for {MAX_SETUPS} setups. Delete one first"
            )));
        }
        None => random_id(),
    };
    app.shared
        .put(&format!("{SETUP}{id}"), json!(setup))
        .await?;
    Ok(Json(json!({ "id": id })))
}

async fn remove(
    State(app): State<Arc<App>>,
    Named(id): Named<String>,
) -> Result<Json<Value>, Failure> {
    let item = format!("{SETUP}{id}");
    let known = app.shared.items_of(SETUP).await?;
    if known.iter().any(|known| known.name == item) {
        app.shared.put(&item, Value::Null).await?;
    }
    Ok(Json(json!({ "ok": true })))
}

/// The choices of a form or a session, as other servers understand them.
async fn about(State(app): State<Arc<App>>, body: Body) -> Result<Json<Value>, Failure> {
    #[derive(Deserialize)]
    struct Wanted {
        folder: Option<String>,
        session: Option<String>,
        apps: Option<Vec<String>>,
    }
    let wanted: Wanted = read_private_up_to(body, MAX_BODY).await?;
    let (folder, begun) = match (&wanted.session, wanted.folder) {
        (Some(id), _) => {
            let session = app.agents.session(id);
            let session = session.ok_or_else(|| bad("This session is gone"))?;
            let folder = session.folder.clone().zip(app.agents.project_of(id));
            let (folder, key) = folder.ok_or_else(|| bad("This session has no folder"))?;
            // Its copy goes away, and the project stays.
            let inside = inside(Path::new(&folder));
            let folder = Path::new(&key).join(inside).to_string_lossy().into_owned();
            (folder, Some(session))
        }
        (None, Some(folder)) => (check_folder(&folder).map_err(bad)?, None),
        (None, None) => return Err(bad("Choose a folder first")),
    };
    let key = project::key(Path::new(&folder)).ok_or_else(|| bad("Choose another folder"))?;
    let project = Project {
        name: project::name(&key),
        machine: app.shared.id().await?,
        roots: app.links.roots(&key).await,
        inside: inside(Path::new(&folder)).to_string_lossy().into_owned(),
        path: folder,
    };
    let named = async |ids: &Option<Vec<String>>| match ids {
        None => Ok(None),
        Some(ids) => app.agents.connected.named(ids).await.map(Some),
    };
    let Some(session) = begun else {
        let apps = named(&wanted.apps).await?;
        return Ok(Json(json!({ "project": project, "apps": apps })));
    };
    let num = app.store.session_num(&session.id).unwrap_or_default();
    let read = app.store.read(move |conn| {
        let chosen = store::read_live(conn, num)?.map(|live| live.chosen);
        Ok((chosen.unwrap_or_default(), store::first_message(conn, num)?))
    });
    let (options, text) = read.await?;
    Ok(Json(json!({
        "project": project,
        "apps": named(&session.begun.apps).await?,
        "options": options,
        "text": text,
    })))
}

/// What the agents of a project may use, to choose from.
async fn choices(
    State(app): State<Arc<App>>,
    Query(Folder { path }): Query<Folder>,
) -> Result<Json<Value>, Failure> {
    let folder = check_folder(&path).map_err(bad)?;
    let key = project::key(Path::new(&folder));
    let apps = app.agents.connected.names(key.as_deref()).await?;
    let mut names = BTreeSet::new();
    for environment in [Environment::Development, Environment::Staging] {
        let usable = app
            .agents
            .variables
            .usable(key.clone(), environment)
            .await?;
        names.extend(usable.into_keys());
    }
    Ok(Json(json!({ "apps": apps, "variables": names })))
}

/// The part of a path that is inside the repository.
fn inside(folder: &Path) -> PathBuf {
    let mut above = folder.ancestors();
    let top = above.find(|top| top.join(".git").symlink_metadata().is_ok());
    let inside = top.and_then(|top| folder.strip_prefix(top).ok());
    inside.unwrap_or(Path::new("")).to_owned()
}

async fn check(State(app): State<Arc<App>>, body: Body) -> Result<Json<Value>, Failure> {
    look(&app, body, false).await
}

pub async fn check_for_phone(
    State(app): State<Arc<App>>,
    body: Body,
) -> Result<Json<Value>, Failure> {
    look(&app, body, true).await
}

async fn look(app: &Arc<App>, body: Body, is_phone: bool) -> Result<Json<Value>, Failure> {
    #[derive(Deserialize)]
    struct Check {
        setup: Setup,
        /// It came from a phone, through another server.
        #[serde(default)]
        phone: bool,
    }
    let Check { setup, phone } = read_private_up_to(body, MAX_BODY).await?;
    if !setup.is_sound() {
        return Err(bad("ADE cannot read this setup"));
    }
    Ok(Json(json!(find(app, &setup, is_phone || phone).await?)))
}

/// Looks for everything that a setup names on this server.
pub async fn find(app: &Arc<App>, setup: &Setup, is_phone: bool) -> Result<Found, Failure> {
    let shown = |text: &str| visible_line(text).into_owned();
    let mut gone = Vec::new();
    let folder = find_folder(app, &setup.project, is_phone).await?;
    let name = shown(&setup.project.name);
    if is_phone && folder.is_none() {
        // A phone can't look for folders, so this is the same for one that is there. It hears
        // nothing of apps and variables either.
        let line = "A phone can start only in a project that had a session there, and not in a \
                    folder inside it";
        return Ok(Found {
            folder,
            agent: None,
            apps: setup.apps.as_ref().map(|_| Vec::new()),
            app_names: None,
            missing: vec![missing(What::Project, line)],
        });
    }
    if folder.is_none() {
        let words = format!("The project {name} is not on this server");
        gone.push(missing(What::Project, words));
    }
    let agents = &app.agents;
    let agent = agent_of(agents, setup);
    match &agent {
        None => {
            let name = shown(&setup.agent.name);
            let words = format!("The agent {name} is not on this server");
            gone.push(missing(What::Agent, words));
        }
        Some(id) => {
            if let Err(problem) = options::check(&agents.offers(id).await?, &setup.options) {
                let words = match setup.model.as_deref().map(shown) {
                    Some(model) => format!("{model}: {problem} on this server"),
                    None => format!("On this server, {problem}"),
                };
                gone.push(missing(What::Model, words));
            }
            if setup.permission == Permission::Edits
                && agents.program(id).is_some_and(|p| p.ask_mode.is_none())
            {
                gone.push(missing(What::Agent, EDITS_NEED_ASKING));
            }
        }
    }
    let key = folder.as_deref().and_then(|f| project::key(Path::new(f)));
    let (apps, app_names) = match &setup.apps {
        None => (None, None),
        Some(wanted) => {
            let who = Who {
                project: key.as_deref(),
                agent: agent.as_deref(),
            };
            let (found, lines) = agents.connected.find(wanted, who).await?;
            gone.extend(lines.into_iter().map(|line| missing(What::App, line)));
            let (ids, names) = found.into_iter().unzip();
            (Some(ids), Some(names))
        }
    };
    let lines = without_value(app, key, &setup.variables).await?;
    gone.extend(lines.into_iter().map(|line| missing(What::Variable, line)));
    Ok(Found {
        folder,
        agent,
        apps,
        app_names,
        missing: gone,
    })
}

/// The id that the agent of a setup has here.
pub fn agent_of(agents: &Agents, setup: &Setup) -> Option<String> {
    let all = agents.list();
    let same_id = all.iter().find(|(id, _)| *id == setup.agent.id);
    let named = || {
        let mut named = { all.iter() }.filter(|(_, known)| {
            // Two with one name are none.
            known.program.name == setup.agent.name
        });
        named.next().filter(|_| named.next().is_none())
    };
    same_id.or_else(named).map(|(id, _)| id.clone())
}

async fn find_folder(
    app: &Arc<App>,
    wanted: &Project,
    is_phone: bool,
) -> Result<Option<String>, Failure> {
    let may_look = |folder: &String| !is_phone || projects::has(&app.store, folder);
    if app.shared.id().await? == wanted.machine && may_look(&wanted.path) {
        // The way that the user typed it, and only when it is the same project.
        if let Ok(folder) = check_folder(&wanted.path) {
            let key = project::key(Path::new(&folder)).unwrap_or_default();
            let roots = app.links.roots(&key).await;
            if wanted.roots.is_empty() || roots.iter().any(|root| wanted.roots.contains(root)) {
                return Ok(Some(folder));
            }
        }
    }
    let is_plain = |part: Component<'_>| matches!(part, Component::Normal(_));
    if !Path::new(&wanted.inside).components().all(is_plain) {
        return Ok(None);
    }
    for known in projects::list(&app.store, projects::MOST).await? {
        let roots = app.links.roots(&known.path).await;
        if roots.iter().any(|root| wanted.roots.contains(root)) {
            let folder = Path::new(&known.path).join(&wanted.inside);
            let folder = folder.to_string_lossy().into_owned();
            if may_look(&folder)
                && let Ok(folder) = check_folder(&folder)
            {
                return Ok(Some(folder));
            }
        }
    }
    Ok(None)
}

/// Looks at the choices of a new session, before anything starts.
pub async fn check_choices(
    app: &Arc<App>,
    folder: &str,
    agent: &str,
    begun: &Begun,
    variables: &[String],
) -> Result<(), Failure> {
    let long = |name: &String| name.len() > MAX_WORD;
    let apps = begun.apps.as_deref().unwrap_or_default();
    if apps.len() > MAX_LIST
        || variables.len() > MAX_LIST
        || begun.setup.iter().chain(apps).chain(variables).any(long)
    {
        return Err(bad("This is too much for a session"));
    }
    let folder = check_folder(folder).map_err(bad)?;
    let key = project::key(Path::new(&folder));
    let who = Who {
        project: key.as_deref(),
        agent: Some(agent),
    };
    let mut missing = app.agents.connected.gone(apps, who).await?;
    missing.extend(without_value(app, key, variables).await?);
    if missing.is_empty() {
        Ok(())
    } else {
        Err(bad(format!("{}. So nothing started", missing.join(". "))))
    }
}

/// A line for each variable that has no value for this project.
async fn without_value(
    app: &Arc<App>,
    project: Option<String>,
    wanted: &[String],
) -> Result<Vec<String>, Failure> {
    if wanted.is_empty() {
        return Ok(Vec::new());
    }
    let mut left: Vec<&String> = wanted.iter().collect();
    // One of the two is enough, because the agent names the one that it wants.
    for environment in [Environment::Development, Environment::Staging] {
        let usable = app
            .agents
            .variables
            .usable(project.clone(), environment)
            .await?;
        left.retain(|name| {
            let there = usable.get(*name);
            !there.is_some_and(|one| one.value.is_some() && !one.unseen)
        });
    }
    let line = |name: &String| format!("The variable {} has no value here", visible_line(name));
    Ok(left.into_iter().map(line).collect())
}

/// Files that can change what an agent may do or what it is told, and those that make a folder a
/// repository of Git, whose settings can run a program. None of them begins with a dot.
const SETTINGS: [&str; 10] = [
    "opencode.json",
    "opencode.jsonc",
    "agents.md",
    "claude.md",
    "gemini.md",
    "head",
    "config",
    "config.worktree",
    "commondir",
    "gitdir",
];

/// Whether an agent may change all these files when the user allowed edits in the copy. `folder` is
/// the one of the session.
pub fn may_edit(folder: &Path, paths: &[&str]) -> bool {
    !paths.is_empty() && paths.iter().all(|path| is_harmless(folder, path))
}

fn is_harmless(folder: &Path, path: &str) -> bool {
    let path = Path::new(path);
    // The agent can be in another folder by now, or read `~` in its own way. So only whole paths.
    let Ok(inside) = path.strip_prefix(folder) else {
        return false;
    };
    let is_plain = |part: Component<'_>| match part {
        Component::Normal(name) => {
            let name = name.to_string_lossy();
            // Some agents write several files as one text.
            let is_one = name.trim() == name && !name.contains([',', ';', '\n', '\r']);
            is_one && !name.starts_with('.')
        }
        _ => false,
    };
    let Some(name) = inside.file_name().map(|name| name.to_string_lossy()) else {
        return false;
    };
    let is_setting = SETTINGS.iter().any(|one| name.eq_ignore_ascii_case(one));
    if is_setting || !inside.components().all(is_plain) {
        return false;
    }
    // No part of it may be a link, because that can lead anywhere.
    let mut place = folder.to_owned();
    if place.canonicalize().ok().as_deref() != Some(folder) {
        return false;
    }
    for part in inside.components() {
        place.push(part);
        match place.symlink_metadata() {
            // The same file can be in another place, too.
            Ok(about) if about.is_symlink() || (about.is_file() && about.nlink() > 1) => {
                return false;
            }
            Ok(_) => {}
            Err(error) => return error.kind() == std::io::ErrorKind::NotFound,
        }
    }
    true
}

/// Says whether two apps on two servers are the same.
pub fn print_of(place: &impl Serialize) -> String {
    let text = json!(place).to_string();
    let digest = digest::digest(&digest::SHA256, text.as_bytes());
    digest.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_files_in_the_copy_should_be_edited_without_asking() {
        let top = tempfile::tempdir().unwrap();
        let top = top.path().canonicalize().unwrap();
        let folder = top.join("copy");
        std::fs::create_dir_all(folder.join("src")).unwrap();
        std::fs::write(folder.join("src/a.ts"), "").unwrap();
        std::fs::create_dir(top.join("other")).unwrap();
        std::fs::write(top.join("other/c"), "").unwrap();
        std::os::unix::fs::symlink(top.join("other"), folder.join("link")).unwrap();
        std::os::unix::fs::symlink(top.join("other/b"), folder.join("src/b.ts")).unwrap();
        let full = |path: &str| folder.join(path).to_string_lossy().into_owned();
        for path in ["src/a.ts", "src/new.ts", "new/deep/c.ts", "a..b.ts"] {
            assert!(may_edit(&folder, &[&full(path)]), "{path}");
            assert!(!may_edit(&folder, &[path]), "{path}");
        }
        std::fs::hard_link(top.join("other/c"), folder.join("src/c.ts")).unwrap();
        for path in [
            "",
            ".",
            "src/..",
            "src/../a.ts",
            "../other/b",
            ".git/config",
            "sub/HEAD",
            "config",
            "Config.worktree",
            "CLAUDE.md",
            "src/c.ts",
            "src/a.ts, /etc/hosts",
            "src/a.ts ",
            ".env",
            "src/.claude/settings.json",
            "OpenCode.json",
            "link/b",
            "src/b.ts",
            "src/a.ts/b",
        ] {
            let path = full(path);
            assert!(!may_edit(&folder, &[&path]), "{path}");
            assert!(!may_edit(&folder, &[&full("src/a.ts"), &path]), "{path}");
        }
        for path in [
            "/etc/hosts",
            " /etc/hosts",
            "~/x.plist",
            "file:///etc/hosts",
            "$HOME/x",
        ] {
            assert!(!may_edit(&folder, &[path]), "{path}");
        }
        assert!(!may_edit(&folder, &[]));
        let gone = top.join("gone");
        assert!(!may_edit(&gone, &[&gone.join("a.ts").to_string_lossy()]));
    }
}
