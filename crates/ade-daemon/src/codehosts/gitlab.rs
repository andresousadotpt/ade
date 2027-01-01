//! The API of GitLab, on gitlab.com and on a server of one's own. Only its REST part is used.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use super::About;
use super::read::{
    Approvals, Change, Check, Comment, Detail, Item, ItemKind, MANY, Mine, NewChange, PER_PAGE,
    Page, Person, Place, Project, Trust, check_commit, flag, line, lines, link, list, need, next,
    page, project_path, text, time, when,
};
use super::send::{Host, Problem};

/// For the comments on one page. A thread can have many.
const MAX_NOTES: usize = 500;
/// Who has this role may change the project.
const DEVELOPER: u64 = 30;

/// The address of a project in the API. Its path is one part there.
fn project(path: &str) -> String {
    format!("/projects/{}", path.replace('/', "%2F"))
}

fn items_of(kind: ItemKind) -> &'static str {
    match kind {
        ItemKind::Issue => "issues",
        ItemKind::Change => "merge_requests",
    }
}

pub async fn about(host: &Host<'_>) -> Result<About, Problem> {
    let (user, token) = tokio::join!(host.get("/user"), host.get("/personal_access_tokens/self"));
    let user = user?.body;
    let login = need(line(&user["username"]))?;
    let mut about = About {
        name: line(&user["name"]).unwrap_or_else(|| login.clone()),
        login,
        rights: None,
        ends_at: None,
    };
    match token {
        Ok(token) => {
            let all = |from: &'_ Value| lines(from.as_array().into_iter().flatten(), MANY);
            let mut rights: BTreeSet<_> = all(&token.body["scopes"]).into_iter().collect();
            let granular = token.body["granular_scopes"].as_array();
            let parts = granular.into_iter().flatten().take(MANY);
            let more: BTreeSet<_> = parts.flat_map(|part| all(&part["permissions"])).collect();
            // The word alone only says that there is a list.
            if !(more.is_empty() && rights.contains("granular")) {
                rights.extend(more);
                about.rights = Some(rights.into_iter().take(MANY).collect());
            }
            about.ends_at = match &token.body["expires_at"] {
                Value::Null => None,
                end => Some(need(end.as_str().and_then(time))?),
            };
        }
        // The sign-in of a program is no such token, and an older GitLab has no such answer.
        Err(Problem::Ended | Problem::NoRights | Problem::NotFound | Problem::Strange) => {}
        Err(problem) => return Err(problem),
    }
    Ok(about)
}

pub async fn projects(host: &Host<'_>, at: &str) -> Result<Page<Project>, Problem> {
    let at = page(at)?;
    let path = format!(
        "/projects?membership=true&order_by=last_activity_at&per_page={PER_PAGE}&page={at}"
    );
    let answer = host.get(&path).await?;
    let all = list(&answer.body, PER_PAGE)?.iter();
    let all = all.map(|one| project_of(host, one));
    Ok(Page {
        all: all.collect::<Result<_, _>>()?,
        next: next(&answer.headers, at),
    })
}

fn project_of(host: &Host<'_>, one: &Value) -> Result<Project, Problem> {
    let path = project_path(one["path_with_namespace"].as_str())?;
    Ok(Project {
        name: need(line(&one["name"]))?,
        url: format!("{}/{path}", host.target.address),
        path,
        private: one["visibility"] != "public",
        archived: flag(&one["archived"]),
        branch: line(&one["default_branch"]),
    })
}

pub async fn one_project(host: &Host<'_>, path: &str) -> Result<Project, Problem> {
    project_of(host, &host.get(&project(path)).await?.body)
}

/// Makes a merge request of a branch that is there already.
pub async fn create(host: &Host<'_>, new: &NewChange) -> Result<Item, Problem> {
    // A draft is only a word in its title.
    let draft = if new.draft { "Draft: " } else { "" };
    let body = json!({
        "title": format!("{draft}{}", new.title),
        "description": new.text,
        "source_branch": new.from,
        "target_branch": new.to,
    });
    let path = format!("{}/merge_requests", project(&new.project));
    let made = host.post(&path, &body).await?;
    item(host, &made.body, ItemKind::Change)
}

/// Answers in a thread, or begins a new one.
pub async fn write(
    host: &Host<'_>,
    place: &Place<'_>,
    thread: Option<&str>,
    text: &str,
) -> Result<Comment, Problem> {
    let Place { kind, number, .. } = place;
    let item = format!("{}/{}/{number}", project(place.project), items_of(*kind));
    let path = match thread {
        Some(thread) => format!("{item}/discussions/{thread}/notes"),
        None => format!("{item}/notes"),
    };
    let made = host.post(&path, &json!({ "body": text })).await?.body;
    let mut made = comment(thread.unwrap_or_default().to_owned(), &made)?;
    // The user wrote it.
    made.author.trust = Trust::Inside;
    Ok(made)
}

/// The first line that GitLab would take as a command, such as `/merge`.
pub fn command_in(text: &str) -> Option<&str> {
    let is_command = |line: &&str| {
        let word = line.split_whitespace().next().unwrap_or_default();
        let name = word.strip_prefix('/').unwrap_or_default();
        !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphabetic() || b == b'_')
    };
    text.lines().map(str::trim).find(is_command)
}

pub async fn mine(
    host: &Host<'_>,
    login: &str,
    mine: Mine,
    at: &str,
) -> Result<Page<Item>, Problem> {
    let (kind, question) = match mine {
        // Older ones don't know the word for it.
        Mine::Review => (
            ItemKind::Change,
            format!("scope=all&reviewer_username={}", escape(login)),
        ),
        Mine::Created => (ItemKind::Change, "scope=created_by_me".to_owned()),
        Mine::Assigned => (ItemKind::Issue, "scope=assigned_to_me".to_owned()),
    };
    items_at(host, &format!("/{}?{question}", items_of(kind)), kind, at).await
}

/// For a login, which has only letters, numbers, `-`, `_` and `.` there. Anything else is written so
/// that it stays one value.
fn escape(text: &str) -> String {
    let mut clean = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.".contains(&byte) {
            clean.push(char::from(byte));
        } else {
            clean.push_str(&format!("%{byte:02X}"));
        }
    }
    clean
}

pub async fn items(
    host: &Host<'_>,
    path: &str,
    kind: ItemKind,
    at: &str,
) -> Result<Page<Item>, Problem> {
    items_at(
        host,
        &format!("{}/{}?scope=all", project(path), items_of(kind)),
        kind,
        at,
    )
    .await
}

async fn items_at(
    host: &Host<'_>,
    path: &str,
    kind: ItemKind,
    at: &str,
) -> Result<Page<Item>, Problem> {
    let at = page(at)?;
    let path = format!("{path}&state=opened&order_by=updated_at&per_page={PER_PAGE}&page={at}");
    let answer = host.get(&path).await?;
    let all = list(&answer.body, PER_PAGE)?
        .iter()
        .map(|one| item(host, one, kind));
    Ok(Page {
        all: all.collect::<Result<_, _>>()?,
        next: next(&answer.headers, at),
    })
}

fn item(host: &Host<'_>, one: &Value, kind: ItemKind) -> Result<Item, Problem> {
    let number = need(one["iid"].as_u64())?;
    // `group/project#12` and `group/project!12`.
    let full = need(one["references"]["full"].as_str())?;
    let path = project_path(full.rsplit_once(['#', '!']).map(|(path, _)| path))?;
    let what = items_of(kind);
    Ok(Item {
        kind,
        url: format!("{}/{path}/-/{what}/{number}", host.target.address),
        project: path,
        number,
        title: need(line(&one["title"]))?,
        state: match need(one["state"].as_str())? {
            "opened" | "reopened" => "open",
            "merged" => "merged",
            _ => "closed",
        },
        draft: flag(&one["draft"]),
        author: Person {
            login: login(&one["author"]),
            trust: Trust::Unknown,
        },
        updated_at: when(&one["updated_at"]),
        labels: lines(one["labels"].as_array().into_iter().flatten(), MANY),
        comments: one["user_notes_count"].as_u64(),
    })
}

fn login(user: &Value) -> String {
    line(&user["username"]).unwrap_or_else(|| "ghost".to_owned())
}

/// Who of these may change the project, by their numbers. One question for all.
async fn trust(
    host: &Host<'_>,
    path: &str,
    users: BTreeSet<u64>,
) -> Result<BTreeMap<u64, Trust>, Problem> {
    if users.is_empty() {
        return Ok(BTreeMap::new());
    }
    // The others stay unknown.
    let users: BTreeSet<_> = users.into_iter().take(MANY).collect();
    let wanted: String = users
        .iter()
        .map(|user| format!("&user_ids[]={user}"))
        .collect();
    let path = format!(
        "{}/members/all?per_page=100{}",
        project(path),
        wanted.replace("[]", "%5B%5D")
    );
    let members = match host.get(&path).await {
        Ok(answer) => answer.body,
        Err(Problem::NoRights | Problem::NotFound) => return Ok(BTreeMap::new()),
        Err(problem) => return Err(problem),
    };
    let mut known: BTreeMap<_, _> = users
        .into_iter()
        .map(|user| (user, Trust::Outside))
        .collect();
    for one in list(&members, MANY)? {
        if let Some(user) = one["id"].as_u64()
            && one["access_level"].as_u64() >= Some(DEVELOPER)
            && let Some(trust) = known.get_mut(&user)
        {
            *trust = Trust::Inside;
        }
    }
    Ok(known)
}

pub async fn detail(host: &Host<'_>, place: &Place<'_>) -> Result<Detail, Problem> {
    let path = format!(
        "{}/{}/{}",
        project(place.project),
        items_of(place.kind),
        place.number
    );
    let one = host.get(&path).await?.body;
    let mut item = item(host, &one, place.kind)?;
    let author = one["author"]["id"].as_u64();
    let known = trust(host, place.project, author.into_iter().collect()).await?;
    item.author.trust = trust_of(&known, &one["author"]);
    let change = match place.kind {
        ItemKind::Issue => None,
        ItemKind::Change => {
            let approvals = match host.get(&format!("{path}/approvals")).await {
                Ok(answer) => approvals(&answer.body),
                Err(Problem::NoRights | Problem::NotFound) => Approvals::default(),
                Err(problem) => return Err(problem),
            };
            Some(change(&one, &item, approvals)?)
        }
    };
    Ok(Detail {
        item,
        text: text(&one["description"]),
        change,
    })
}

fn trust_of(known: &BTreeMap<u64, Trust>, author: &Value) -> Trust {
    let id = author["id"].as_u64();
    let trust = id.and_then(|id| known.get(&id));
    trust.copied().unwrap_or(Trust::Unknown)
}

fn change(one: &Value, item: &Item, approvals: Approvals) -> Result<Change, Problem> {
    let reason = line(&one["detailed_merge_status"]);
    let merge = match reason.as_deref() {
        _ if item.state != "open" || item.draft => "no",
        Some("mergeable") => "ready",
        Some("unchecked" | "checking" | "preparing" | "approvals_syncing") | None => "checking",
        Some("conflict") => "conflicts",
        Some("not_open" | "draft_status") => "no",
        Some(_) => "blocked",
    };
    Ok(Change {
        from: need(line(&one["source_branch"]))?,
        to: need(line(&one["target_branch"]))?,
        // There is none while it is being prepared.
        commit: line(&one["sha"])
            .filter(|commit| check_commit(commit))
            .unwrap_or_default(),
        fork: one["source_project_id"] != one["target_project_id"],
        added: None,
        removed: None,
        // It is a text, and "1000+" when there are too many.
        files: one["changes_count"]
            .as_str()
            .and_then(|count| count.parse().ok()),
        merge,
        reason: reason.filter(|_| merge == "blocked"),
        approvals,
    })
}

/// Its word `approved` is true also when nobody approved and nobody had to, so that is not used.
fn approvals(answer: &Value) -> Approvals {
    let by = answer["approved_by"].as_array();
    Approvals {
        by: by
            .into_iter()
            .flatten()
            .take(MANY)
            .map(|one| login(&one["user"]))
            .collect(),
        wanted: answer["approvals_required"].as_u64(),
        changes: Vec::new(),
    }
}

pub async fn comments(
    host: &Host<'_>,
    place: &Place<'_>,
    at: &str,
) -> Result<Page<Comment>, Problem> {
    let at = page(at)?;
    let path = format!(
        "{}/{}/{}/discussions?per_page={PER_PAGE}&page={at}",
        project(place.project),
        items_of(place.kind),
        place.number
    );
    let answer = host.get(&path).await?;
    let mut notes = Vec::new();
    for thread in list(&answer.body, PER_PAGE)? {
        let id = need(line(&thread["id"]))?;
        for note in list(&thread["notes"], MAX_NOTES)? {
            // "changed the title", and such.
            if !flag(&note["system"]) && notes.len() < MAX_NOTES {
                notes.push((id.clone(), note));
            }
        }
    }
    let users = notes
        .iter()
        .filter_map(|(_, note)| note["author"]["id"].as_u64())
        .collect();
    let known = trust(host, place.project, users).await?;
    let all = notes
        .into_iter()
        .map(|(thread, note)| -> Result<_, Problem> {
            let mut comment = comment(thread, note)?;
            comment.author.trust = trust_of(&known, &note["author"]);
            Ok(comment)
        });
    Ok(Page {
        all: all.collect::<Result<_, _>>()?,
        next: next(&answer.headers, at),
    })
}

/// Nothing is known here about who wrote it.
fn comment(thread: String, note: &Value) -> Result<Comment, Problem> {
    let position = &note["position"];
    Ok(Comment {
        id: need(note["id"].as_u64())?.to_string(),
        author: Person {
            login: login(&note["author"]),
            trust: Trust::Unknown,
        },
        text: text(&note["body"]),
        at: when(&note["created_at"]),
        path: line(&position["new_path"]),
        line: position["new_line"]
            .as_u64()
            .or_else(|| position["old_line"].as_u64()),
        resolved: flag(&note["resolvable"]).then(|| flag(&note["resolved"])),
        thread,
    })
}

/// The jobs of the last pipeline of a merge request, and whether some can be missing.
pub async fn checks(
    host: &Host<'_>,
    path: &str,
    number: u64,
) -> Result<(Vec<Check>, bool), Problem> {
    let base = project(path);
    let one = host
        .get(&format!("{base}/merge_requests/{number}"))
        .await?
        .body;
    let Some(pipeline) = one["head_pipeline"]["id"].as_u64() else {
        // None, or the token can't see it.
        return Ok((Vec::new(), false));
    };
    // It can run in the project of a fork.
    let owner = one["head_pipeline"]["project_id"].as_u64();
    let base = owner.map_or(base, |owner| format!("/projects/{owner}"));
    let path_of = format!("{base}/pipelines/{pipeline}/jobs?per_page=100");
    let answer = match host.get(&path_of).await {
        Ok(answer) => answer,
        Err(Problem::NoRights | Problem::NotFound) => return Ok((Vec::new(), true)),
        Err(problem) => return Err(problem),
    };
    let all = list(&answer.body, MANY)?
        .iter()
        .map(|job| -> Result<_, Problem> {
            let id = need(job["id"].as_u64())?;
            let may_fail = flag(&job["allow_failure"]);
            Ok(Check {
                id: id.to_string(),
                name: need(line(&job["name"]))?,
                state: match job["status"].as_str() {
                    Some("success") => "passed",
                    Some("failed" | "canceled") if may_fail => "warning",
                    Some("failed" | "canceled") => "failed",
                    Some("running" | "canceling") => "running",
                    Some("skipped" | "manual") => "skipped",
                    _ => "waiting",
                },
                url: link(&job["web_url"]),
                group: line(&job["stage"]),
            })
        });
    let partly = next(&answer.headers, 1).is_some();
    Ok((all.collect::<Result<_, _>>()?, partly))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_that_gitlab_would_run_should_be_found() {
        for (text, line) in [
            ("Done.\n/merge", Some("/merge")),
            ("  /assign @me ", Some("/assign @me")),
            ("/remove_due_date", Some("/remove_due_date")),
            ("/usr/bin is missing", None),
            ("a /merge b", None),
            ("/", None),
            ("// a comment", None),
        ] {
            assert_eq!(command_in(text), line, "{text}");
        }
    }
}
