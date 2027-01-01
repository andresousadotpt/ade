//! Pushes the branch of a session, so that a pull request can be made of it. `docs/issues.md` is
//! the contract.
//!
//! An agent can change the settings of a project. They could send the branch somewhere else, or
//! start a program. So the push runs in an empty repository that only borrows the objects.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::extract::{Path as InPath, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use ring::digest;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::App;
use crate::backup::Address;
use crate::describe::visible_line;
use crate::git::{self, Git, Problem};
use crate::http::Failure;

/// For the whole push. The first one of a project can be large.
const PUSH_TIME: Duration = Duration::from_secs(10 * 60);
const MAX_COMMITS: usize = 50;
const MAX_BRANCH: usize = 200;
const MAX_SHALLOW: u64 = 1024 * 1024;
/// How much the new commits of a branch may be together, without their files.
const MAX_CHECKED: usize = 64 * 1024 * 1024;
const FOLDER: &str = "pushes";

const WRONG_ADDRESS: &str = "ADE pushes only to an address with https or ssh, and without a password in it. The one of \
                             this project is another one";

#[derive(Default, Serialize)]
pub struct Push {
    branch: Option<String>,
    commit: Option<String>,
    url: Option<String>,
    place: Option<String>,
    main: Option<String>,
    commits: Vec<Commit>,
    more: usize,
    dirty: bool,
    problem: Option<String>,
    #[serde(skip)]
    remote: Option<String>,
}

#[derive(Serialize)]
struct Commit {
    id: String,
    title: String,
}

/// Left behind by a server that ended in the middle.
pub fn clear(data: &Path) {
    let _ = std::fs::remove_dir_all(data.join(FOLDER));
}

/// The remote of a project, and its address. An error says why there is no good one.
async fn remote_of(git: &Git) -> Result<(String, String), String> {
    let failed = |problem: Problem| format!("Git says: {problem}");
    let all = git.line(["remote"]).await.map_err(failed)?;
    let names: Vec<_> = all.lines().collect();
    let name = match names[..] {
        [] => return Err("This project has no address to push to".to_owned()),
        [only] => only,
        _ if names.contains(&"origin") => "origin",
        _ => {
            let words = "This project has several addresses, and none of them is called origin";
            return Err(words.to_owned());
        }
    };
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"-_./".contains(&byte);
    if name.starts_with('-') || !name.bytes().all(plain) {
        return Err("ADE cannot use the name of this remote".to_owned());
    }
    for key in ["pushurl", "url"] {
        let key = format!("remote.{name}.{key}");
        let Ok(found) = git.line(["config", "--get-all", &key]).await else {
            continue;
        };
        return match (found.lines().count(), Address::read(&found)) {
            (2.., _) => Err("This project pushes to several places at once".to_owned()),
            (_, Ok(Address::Remote(url))) => Ok((name.to_owned(), url)),
            _ => Err(WRONG_ADDRESS.to_owned()),
        };
    }
    Err("This project has no address to push to".to_owned())
}

/// Where a repository is on the web, such as `github.com/acme/api`.
fn place_of(url: &str) -> Option<String> {
    let (host, path) = match url.split_once("://") {
        Some((_, rest)) => rest.split_once('/')?,
        None => url.split_once(':')?,
    };
    let host = host.rsplit('@').next()?;
    // Over ssh, the port says nothing about the address on the web.
    let host = host.rsplit_once(':').map_or(host, |(host, _)| host);
    let path = path.trim_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    Some(format!("{}/{path}", host.to_lowercase()))
}

/// For the form of a new session, which looks for the folder of an issue.
pub async fn origin(git: &Git) -> Option<String> {
    let (_, url) = remote_of(git).await.ok()?;
    place_of(&url)
}

async fn look(folder: &Path) -> Result<(Git, Push), Problem> {
    let git = Git::new(folder, git::TIME).await?;
    let mut push = Push::default();
    let Some(place) = git.place().await? else {
        push.problem = Some("This folder has no Git".to_owned());
        return Ok((git, push));
    };
    (push.branch, push.commit) = (place.branch, place.head);
    let Some(commit) = push.commit.clone() else {
        push.problem = Some("There is no commit yet".to_owned());
        return Ok((git, push));
    };
    let status = [
        "status",
        "--porcelain",
        "-z",
        "--untracked-files=normal",
        "--ignore-submodules=dirty",
    ];
    push.dirty = git.says_anything(status).await?;
    let (remote, url) = match remote_of(&git).await {
        Ok(found) => found,
        Err(problem) => {
            push.problem = Some(problem);
            return Ok((git, push));
        }
    };
    push.place = place_of(&url);
    push.url = Some(url);
    let heads = format!("refs/remotes/{remote}/");
    let head = format!("{heads}HEAD");
    let main = git.line(["symbolic-ref", "--quiet", &head]).await.ok();
    push.main = main.and_then(|main| Some(main.strip_prefix(&heads)?.to_owned()));
    let new = new_commits(&git, &commit, &[format!("--remotes={remote}")]).await?;
    (push.commits, push.more) = titles(&git, &new).await?;
    let lfs = ["grep", "-l", "-F", "-e", "filter=lfs", &commit, "--"];
    let lfs = lfs.into_iter().chain([":(glob)**/.gitattributes"]);
    // Without any, this ends with an error.
    if git.says_anything(lfs).await.unwrap_or(false) {
        push.problem = Some(
            "This project keeps files with Git LFS, and ADE can't push those. Push it in a \
             terminal"
                .to_owned(),
        );
    }
    push.remote = Some(remote);
    Ok((git, push))
}

/// The ids of the commits that are not there yet, the newest one first. `there` is what is.
async fn new_commits(git: &Git, commit: &str, there: &[String]) -> Result<Vec<String>, Problem> {
    let args = ["rev-list", commit, "--not"].map(str::to_owned);
    let found = git.answer(args.iter().chain(there)).await?;
    let found = String::from_utf8_lossy(&found);
    Ok(found.lines().map(str::to_owned).collect())
}

/// The first of them with their titles, and how many others there are.
async fn titles(git: &Git, ids: &[String]) -> Result<(Vec<Commit>, usize), Problem> {
    let shown = &ids[..ids.len().min(MAX_COMMITS)];
    let found = read_commits(git, shown).await?;
    let commits = shown.iter().map(|id| {
        let title = found.get(id).map_or("", |about| about.title.as_str());
        Commit {
            id: id.clone(),
            title: visible_line(title).chars().take(MAX_BRANCH).collect(),
        }
    });
    Ok((commits.collect(), ids.len() - shown.len()))
}

struct About {
    parents: Vec<String>,
    title: String,
}

/// Reads commits, and checks that each one is what its id says. An agent can write anything into
/// the objects of a project, and Git itself believes them.
async fn read_commits(git: &Git, ids: &[String]) -> Result<HashMap<String, About>, Problem> {
    let broken = || Problem::Failed("a commit of this project is broken".to_owned());
    let mut asked = ids.join("\n");
    asked.push('\n');
    let found = git
        .ask(["cat-file", "--batch"], Some(asked.as_bytes()), MAX_CHECKED)
        .await?;
    let mut rest = found.as_slice();
    let mut all = HashMap::new();
    for id in ids {
        // `<id> commit <size>`, and then so many bytes.
        let end = rest.iter().position(|&byte| byte == b'\n');
        let (head, body) = rest.split_at(end.ok_or_else(broken)?);
        let head = String::from_utf8_lossy(head);
        let size = head
            .strip_prefix(id.as_str())
            .and_then(|head| head.strip_prefix(" commit "));
        let size = size.and_then(|size| size.parse::<usize>().ok());
        let size = size.ok_or_else(broken)?;
        let text = body.get(1..=size).ok_or_else(broken)?;
        rest = body.get(size + 2..).ok_or_else(broken)?;
        if name_of(text, id.len()) != *id {
            return Err(broken());
        }
        let text = String::from_utf8_lossy(text);
        let (head, message) = text.split_once("\n\n").unwrap_or((&text, ""));
        let parents = head.lines().filter_map(|line| line.strip_prefix("parent "));
        let about = About {
            parents: parents.map(str::to_owned).collect(),
            // As Git does it: the first lines together are the title.
            title: message
                .trim_start()
                .lines()
                .take_while(|line| !line.trim().is_empty())
                .collect::<Vec<_>>()
                .join(" "),
        };
        all.insert(id.clone(), about);
    }
    Ok(all)
}

/// The id that Git gives to a commit with this text. `length` says which kind of id it is.
fn name_of(text: &[u8], length: usize) -> String {
    let way = match length {
        64 => &digest::SHA256,
        _ => &digest::SHA1_FOR_LEGACY_USE_ONLY,
    };
    let mut name = digest::Context::new(way);
    name.update(format!("commit {}\0", text.len()).as_bytes());
    name.update(text);
    let name = name.finish();
    name.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

/// Whether `commit` has `there` in its history, by commits that were checked.
async fn follows(git: &Git, there: &str, commit: &str) -> Result<bool, Problem> {
    let new = new_commits(git, commit, &[there.to_owned()]).await?;
    let found = read_commits(git, &new).await?;
    let (mut next, mut seen) = (vec![commit], HashSet::new());
    while let Some(id) = next.pop() {
        if id == there {
            return Ok(true);
        }
        if seen.insert(id)
            && let Some(about) = found.get(id)
        {
            next.extend(about.parents.iter().map(String::as_str));
        }
    }
    Ok(false)
}

fn folder_of(app: &App, id: &str) -> Result<PathBuf, Failure> {
    let session = app.agents.session(id);
    let session = session.ok_or_else(|| {
        let words = "unknown session".to_owned();
        Failure(StatusCode::NOT_FOUND, words)
    })?;
    let folder = session.folder.map(PathBuf::from);
    folder.ok_or_else(|| bad("This session has no folder"))
}

fn bad(words: &str) -> Failure {
    Failure(StatusCode::BAD_REQUEST, words.to_owned())
}

fn words(problem: Problem) -> Failure {
    bad(&match problem {
        Problem::Failed(reason) => format!("Git says: {reason}"),
        other => other.to_string(),
    })
}

pub async fn show(
    State(app): State<Arc<App>>,
    InPath(id): InPath<String>,
) -> Result<Json<Push>, Failure> {
    let (_, push) = look(&folder_of(&app, &id)?).await.map_err(words)?;
    Ok(Json(push))
}

/// What the user saw, and said yes to.
#[derive(Deserialize)]
pub struct Wanted {
    commit: String,
    branch: String,
    /// The branch that the request goes into.
    into: String,
    url: String,
    /// The commits that the dialog showed, and how many others it counted.
    seen: Vec<String>,
    more: usize,
}

/// What became of a push.
enum Sent {
    Done,
    /// Nothing was sent, because more would have gone along than the user saw.
    More(Vec<Commit>, usize),
}

pub async fn push(
    State(app): State<Arc<App>>,
    InPath(id): InPath<String>,
    request: Result<Json<Wanted>, JsonRejection>,
) -> Result<Response, Failure> {
    let wanted = request.map_err(|error| bad(&error.body_text()))?.0;
    let folder = folder_of(&app, &id)?;
    let data = app.data.clone();
    // Goes on when the app is gone, so that nobody has to guess how far it came.
    let pushed = app
        .tasks
        .spawn(async move { send(&data, &folder, &wanted).await });
    let sent = pushed.await.map_err(|error| anyhow::anyhow!(error))??;
    Ok(match sent {
        Sent::Done => Json(json!({ "ok": true })).into_response(),
        Sent::More(commits, more) => {
            let words = "More commits would go along than you saw here. Look at all of them first";
            let body = json!({ "error": words, "commits": commits, "more": more });
            (StatusCode::CONFLICT, Json(body)).into_response()
        }
    })
}

/// An empty repository, which goes away again.
struct Empty(PathBuf);

impl Drop for Empty {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

async fn send(data: &Path, folder: &Path, wanted: &Wanted) -> Result<Sent, Failure> {
    let (own, push) = look(folder).await.map_err(words)?;
    if let Some(problem) = &push.problem {
        return Err(bad(problem));
    }
    let same =
        push.commit.as_ref() == Some(&wanted.commit) && push.url.as_ref() == Some(&wanted.url);
    if !same {
        let words = "The branch has changed since this was shown. Look at it again";
        return Err(Failure(StatusCode::CONFLICT, words.to_owned()));
    }
    let to = format!("refs/heads/{}", wanted.branch);
    let is_name = !wanted.branch.starts_with('-')
        && wanted.branch.len() <= MAX_BRANCH
        && own.answer(["check-ref-format", &to]).await.is_ok();
    if !is_name {
        return Err(bad("A branch can't have this name"));
    }
    let is_main = "ADE doesn't push to the branch that the request goes into, or to the main branch. \
                   Choose another name";
    if wanted.branch == wanted.into {
        return Err(bad(is_main));
    }

    let (empty, git) = borrow(data, folder, &own).await.map_err(words)?;
    let url = wanted.url.as_str();
    let heads = ["ls-remote", "--symref", "--", url, "HEAD", "refs/heads/*"];
    let heads = git.answer(heads).await.map_err(words)?;
    let heads = String::from_utf8_lossy(&heads).into_owned();
    let lines = || heads.lines().filter_map(|line| line.split_once('\t'));
    if lines().any(|(what, name)| name == "HEAD" && what.strip_prefix("ref: ") == Some(to.as_str()))
    {
        return Err(bad(is_main));
    }
    let there = lines().find(|(_, name)| *name == to).map(|(id, _)| id);
    if there != Some(&*wanted.commit) {
        if let Some(there) = there
            && !follows(&git, there, &wanted.commit).await.unwrap_or(false)
        {
            let words = "This branch has commits there that this session doesn't have. ADE never \
                         writes over them. Get them first, or choose another name";
            return Err(bad(words));
        }
        let first = [&to, &format!("refs/heads/{}", wanted.into)];
        let first: Vec<_> = lines()
            .filter(|(id, name)| {
                let is_main = *name == "HEAD" && !id.starts_with("ref: ");
                is_main || first.iter().any(|first| *first == name)
            })
            .map(|(_, name)| name)
            .collect();
        let all: Vec<_> = lines()
            .filter(|(id, _)| !id.starts_with("ref: "))
            .map(|(id, _)| id)
            .collect();
        let new = truly_new(&git, wanted, &all, &first).await;
        let new = new.map_err(words)?;
        let unseen = new.iter().filter(|id| !wanted.seen.contains(id)).count();
        if unseen > wanted.more {
            let (commits, more) = titles(&git, &new).await.map_err(words)?;
            return Ok(Sent::More(commits, more));
        }
        let what = format!("{}:{to}", wanted.commit);
        let args = [
            "push",
            "--quiet",
            "--no-verify",
            "--no-signed",
            "--no-follow-tags",
            "--recurse-submodules=no",
            "--",
            url,
            &what,
        ];
        git.answer(args).await.map_err(words)?;
    }
    // So that nobody counts these commits as new again. It is only what this computer thinks.
    if let Some(remote) = &push.remote {
        let seen = format!("refs/remotes/{remote}/{}", wanted.branch);
        let args = ["update-ref", "--no-deref", &seen, &wanted.commit];
        let _ = own.answer(args).await;
    }
    drop(empty);
    Ok(Sent::Done)
}

/// The commits that the remote doesn't have, by what it says itself. The project can say anything
/// about that. `all` is every commit that a branch there has now, and `first` are the branches that
/// count most: ADE gets these when this computer doesn't know them yet.
async fn truly_new(
    git: &Git,
    wanted: &Wanted,
    all: &[&str],
    first: &[&str],
) -> Result<Vec<String>, Problem> {
    let asked = all.join("\n") + "\n";
    let known = async || -> Result<Vec<String>, Problem> {
        let check = ["cat-file", "--batch-check=%(objectname) %(objecttype)"];
        let found = git.ask(check, Some(asked.as_bytes()), MAX_CHECKED).await?;
        let found = String::from_utf8_lossy(&found);
        let known = found
            .lines()
            .filter_map(|line| line.strip_suffix(" commit"));
        Ok(known.map(str::to_owned).collect())
    };
    let here = known().await?;
    let new = new_commits(git, &wanted.commit, &here).await?;
    let unseen = new.iter().any(|id| !wanted.seen.contains(id));
    if !unseen || here.len() == all.len() || first.is_empty() {
        return Ok(new);
    }
    // So that only what is missing comes here.
    let have = ["update-ref", "refs/ade/have", &wanted.commit];
    git.answer(have).await?;
    let get = [
        "fetch",
        "--quiet",
        "--no-tags",
        "--no-write-fetch-head",
        "--recurse-submodules=no",
        "--",
        &wanted.url,
    ];
    let get = get.into_iter().map(str::to_owned);
    let places = (first.iter().enumerate()).map(|(i, name)| format!("{name}:refs/ade/{i}"));
    git.answer(get.chain(places)).await?;
    new_commits(git, &wanted.commit, &known().await?).await
}

/// A repository without settings and branches, which finds the objects of the project.
async fn borrow(data: &Path, folder: &Path, own: &Git) -> Result<(Empty, Git), Problem> {
    let failed = |error: std::io::Error| Problem::Failed(format!("ADE cannot prepare it: {error}"));
    let path = async |what: &str| -> Result<PathBuf, Problem> {
        let path = own.line(["rev-parse", "--git-path", what]).await?;
        Ok(folder.join(path))
    };
    let objects = path("objects").await?.canonicalize().map_err(failed)?;
    let objects = objects.to_str().filter(|path| !path.contains('\n'));
    let objects = objects.ok_or_else(|| {
        let words = "ADE cannot use a folder with this name";
        Problem::Failed(words.to_owned())
    })?;
    let format = own.line(["rev-parse", "--show-object-format"]).await?;
    let above = data.join(FOLDER);
    std::fs::create_dir_all(&above).map_err(failed)?;
    let name = format!("{}.git", crate::random_id());
    let empty = Empty(above.join(&name));
    let format = format!("--object-format={format}");
    let init = ["init", "--quiet", "--bare", "--template=", &format, &name];
    Git::new(&above, git::TIME).await?.answer(init).await?;
    let info = empty.0.join("objects/info");
    std::fs::create_dir_all(&info).map_err(failed)?;
    std::fs::write(info.join("alternates"), format!("{objects}\n")).map_err(failed)?;
    // Where the history of a project ends that is not all here.
    let shallow = path("shallow").await?;
    let is_small = |about: std::fs::Metadata| about.is_file() && about.len() <= MAX_SHALLOW;
    if shallow.symlink_metadata().is_ok_and(is_small) {
        std::fs::copy(&shallow, empty.0.join("shallow")).map_err(failed)?;
    }
    let mut git = Git::new(&empty.0, PUSH_TIME).await?;
    git.allow_network();
    // It would get the sign-in of the user at another place.
    git.set("http.followRedirects", "false");
    // Git would ask the project for its branches, with the settings of the project.
    git.set("core.alternateRefsCommand", "true");
    Ok((empty, git))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_place_of_a_repository_should_be_the_same_for_every_way_there() {
        for url in [
            "https://github.com/acme/api.git",
            "https://GitHub.com/acme/api",
            "https://github.com/acme/api/",
            "git@github.com:acme/api.git",
            "ssh://git@github.com/acme/api.git",
            "ssh://git@github.com:22/acme/api",
        ] {
            assert_eq!(
                place_of(url).as_deref(),
                Some("github.com/acme/api"),
                "{url}"
            );
        }
        let own = place_of("https://git.acme.dev:8443/gitlab/acme/web/shop.git");
        assert_eq!(own.as_deref(), Some("git.acme.dev/gitlab/acme/web/shop"));
    }
}
