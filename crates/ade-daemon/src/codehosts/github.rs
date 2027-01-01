//! The API of GitHub. Only its REST part is used.

use axum::http::{HeaderMap, HeaderName};
use serde_json::{Value, json};

use super::About;
use super::read::{
    Approvals, Change, Check, Comment, Detail, Item, ItemKind, MANY, Mine, NewChange, PER_PAGE,
    Page, Person, Place, Project, Trust, check_commit, flag, line, lines, link, list, need, next,
    page, project_path, text, time, when,
};
use super::send::{Host, Problem};

const WEB: &str = "https://github.com";
const SCOPES: HeaderName = HeaderName::from_static("x-oauth-scopes");
const ENDS: HeaderName = HeaderName::from_static("github-authentication-token-expiration");

fn header<'a>(headers: &'a HeaderMap, name: &HeaderName) -> Option<&'a str> {
    headers.get(name)?.to_str().ok()
}

/// What the sign-in may do. Nothing when GitHub doesn't say: a fine-grained token has no such header,
/// and an empty one says nothing of use.
pub fn rights(headers: &HeaderMap) -> Option<Vec<String>> {
    let all = header(headers, &SCOPES)?.split(',').map(str::trim);
    let all = all.filter(|one| !one.is_empty()).map(str::to_owned);
    Some(all.take(MANY).collect()).filter(|all: &Vec<_>| !all.is_empty())
}

pub async fn about(host: &Host<'_>) -> Result<About, Problem> {
    let answer = host.get("/user").await?;
    let login = need(line(&answer.body["login"]))?;
    Ok(About {
        name: line(&answer.body["name"]).unwrap_or_else(|| login.clone()),
        login,
        rights: rights(&answer.headers),
        ends_at: header(&answer.headers, &ENDS).and_then(time),
    })
}

pub async fn projects(host: &Host<'_>, at: &str) -> Result<Page<Project>, Problem> {
    let at = page(at)?;
    let path = format!("/user/repos?sort=pushed&per_page={PER_PAGE}&page={at}");
    let answer = host.get(&path).await?;
    let all = list(&answer.body, PER_PAGE)?.iter().map(project_of);
    Ok(Page {
        all: all.collect::<Result<_, _>>()?,
        next: next(&answer.headers, at),
    })
}

fn project_of(one: &Value) -> Result<Project, Problem> {
    let path = project_path(one["full_name"].as_str())?;
    Ok(Project {
        name: need(line(&one["name"]))?,
        url: format!("{WEB}/{path}"),
        path,
        private: flag(&one["private"]),
        archived: flag(&one["archived"]),
        branch: line(&one["default_branch"]),
    })
}

pub async fn project(host: &Host<'_>, path: &str) -> Result<Project, Problem> {
    project_of(&host.get(&format!("/repos/{path}")).await?.body)
}

/// Makes a pull request of a branch that is there already.
pub async fn create(host: &Host<'_>, new: &NewChange) -> Result<Item, Problem> {
    let NewChange { project, .. } = new;
    let body = json!({
        "title": new.title,
        "body": new.text,
        "head": new.from,
        "base": new.to,
        "draft": new.draft,
    });
    let made = host.post(&format!("/repos/{project}/pulls"), &body).await?;
    item(&made.body, project)
}

/// Answers in the thread of a comment on a line. All others have no threads there.
pub async fn write(
    host: &Host<'_>,
    place: &Place<'_>,
    thread: Option<&str>,
    text: &str,
) -> Result<Comment, Problem> {
    let Place {
        project, number, ..
    } = place;
    let (which, path) = match thread.and_then(|thread| thread.strip_prefix('c')) {
        Some(id) => (b'c', format!("pulls/{number}/comments/{id}/replies")),
        None => (b'a', format!("issues/{number}/comments")),
    };
    let path = format!("/repos/{project}/{path}");
    let made = host.post(&path, &json!({ "body": text })).await?;
    comment(&made.body, which)
}

pub async fn mine(host: &Host<'_>, mine: Mine, at: &str) -> Result<Page<Item>, Problem> {
    let at = page(at)?;
    let wanted = match mine {
        Mine::Review => "is:pr+is:open+archived:false+review-requested:@me",
        Mine::Created => "is:pr+is:open+archived:false+author:@me",
        Mine::Assigned => "is:issue+is:open+archived:false+assignee:@me",
    };
    let path = format!("/search/issues?q={wanted}&sort=updated&per_page={PER_PAGE}&page={at}");
    let answer = host.get(&path).await?;
    let all = list(&answer.body["items"], PER_PAGE)?.iter().map(|one| {
        let address = one["repository_url"].as_str();
        let project = address.and_then(|url| url.split_once("/repos/"));
        item(one, &project_path(project.map(|(_, path)| path))?)
    });
    Ok(Page {
        all: all.collect::<Result<_, _>>()?,
        next: next(&answer.headers, at),
    })
}

pub async fn items(
    host: &Host<'_>,
    project: &str,
    kind: ItemKind,
    at: &str,
) -> Result<Page<Item>, Problem> {
    let at = page(at)?;
    let what = match kind {
        ItemKind::Issue => "issues",
        ItemKind::Change => "pulls",
    };
    let path = format!(
        "/repos/{project}/{what}?state=open&sort=updated&direction=desc&per_page={PER_PAGE}&page={at}"
    );
    let answer = host.get(&path).await?;
    // Pull requests are issues too there.
    let issues = list(&answer.body, PER_PAGE)?.iter();
    let wanted = issues.filter(|one| kind == ItemKind::Change || one["pull_request"].is_null());
    let all = wanted.map(|one| item(one, project));
    Ok(Page {
        all: all.collect::<Result<_, _>>()?,
        next: next(&answer.headers, at),
    })
}

fn person(one: &Value) -> Person {
    Person {
        // The account of someone who left is gone.
        login: line(&one["user"]["login"]).unwrap_or_else(|| "ghost".to_owned()),
        trust: match one["author_association"].as_str() {
            Some("OWNER" | "MEMBER" | "COLLABORATOR") => Trust::Inside,
            Some(_) => Trust::Outside,
            None => Trust::Unknown,
        },
    }
}

/// An issue or a pull request, from any list and from its own page.
fn item(one: &Value, project: &str) -> Result<Item, Problem> {
    let number = need(one["number"].as_u64())?;
    // The list of pull requests has a branch, and the list of issues a mark.
    let is_change = !one["pull_request"].is_null() || !one["head"].is_null();
    let merged = !one["merged_at"].is_null() || !one["pull_request"]["merged_at"].is_null();
    let labels = one["labels"].as_array();
    Ok(Item {
        kind: if is_change {
            ItemKind::Change
        } else {
            ItemKind::Issue
        },
        url: format!(
            "{WEB}/{project}/{}/{number}",
            if is_change { "pull" } else { "issues" }
        ),
        project: project.to_owned(),
        number,
        title: need(line(&one["title"]))?,
        state: match need(one["state"].as_str())? {
            "open" => "open",
            _ if merged => "merged",
            _ => "closed",
        },
        draft: flag(&one["draft"]),
        author: person(one),
        updated_at: when(&one["updated_at"]),
        labels: lines(
            labels.into_iter().flatten().map(|label| &label["name"]),
            MANY,
        ),
        comments: one["comments"].as_u64(),
    })
}

pub async fn detail(host: &Host<'_>, place: &Place<'_>) -> Result<Detail, Problem> {
    let Place {
        project, number, ..
    } = place;
    if place.kind == ItemKind::Issue {
        let one = host
            .get(&format!("/repos/{project}/issues/{number}"))
            .await?
            .body;
        // This address answers for pull requests as well.
        if !one["pull_request"].is_null() {
            return Err(Problem::NotFound);
        }
        return Ok(Detail {
            item: item(&one, project)?,
            text: text(&one["body"]),
            change: None,
        });
    }
    let path = format!("/repos/{project}/pulls/{number}");
    let reviews = format!("{path}/reviews?per_page=100");
    let (one, reviews) = tokio::join!(host.get(&path), host.get(&reviews));
    let (one, reviews) = (one?.body, reviews?.body);
    let item = item(&one, project)?;
    let (from, to) = (&one["head"], &one["base"]);
    let merge = match one["mergeable_state"].as_str() {
        _ if item.state != "open" || item.draft => "no",
        _ if one["mergeable"] == false => "conflicts",
        _ if one["mergeable"].is_null() => "checking",
        Some("clean" | "has_hooks" | "unstable") => "ready",
        Some("unknown") | None => "checking",
        Some("dirty") => "conflicts",
        Some(_) => "blocked",
    };
    let change = Change {
        from: need(line(&from["ref"]))?,
        to: need(line(&to["ref"]))?,
        commit: need(line(&from["sha"]).filter(|commit| check_commit(commit)))?,
        fork: from["repo"]["full_name"] != to["repo"]["full_name"],
        added: one["additions"].as_u64(),
        removed: one["deletions"].as_u64(),
        files: one["changed_files"].as_u64(),
        merge,
        reason: None,
        approvals: approvals(list(&reviews, MANY)?),
    };
    Ok(Detail {
        item,
        text: text(&one["body"]),
        change: Some(change),
    })
}

/// The last word of each person counts. A review that only comments takes nothing back.
fn approvals(reviews: &[Value]) -> Approvals {
    let mut last: Vec<(String, &str)> = Vec::new();
    for review in reviews {
        let Some(state @ ("APPROVED" | "CHANGES_REQUESTED" | "DISMISSED")) =
            review["state"].as_str()
        else {
            continue;
        };
        let login = person(review).login;
        last.retain(|(one, _)| *one != login);
        last.push((login, state));
    }
    let with = |wanted: &str| {
        let all = last.iter().filter(|(_, state)| *state == wanted);
        all.map(|(login, _)| login.clone()).collect()
    };
    Approvals {
        by: with("APPROVED"),
        wanted: None,
        changes: with("CHANGES_REQUESTED"),
    }
}

/// A pull request has three lists of them. So `at` has a letter for the list before its number.
pub async fn comments(
    host: &Host<'_>,
    place: &Place<'_>,
    at: &str,
) -> Result<Page<Comment>, Problem> {
    let Place {
        project, number, ..
    } = place;
    let (which, at) = match at.strip_prefix(['b', 'c']) {
        Some(rest) if place.kind == ItemKind::Change => (at.as_bytes()[0], rest),
        _ => (b'a', at),
    };
    let at = page(at)?;
    let (what, after) = match which {
        b'b' => (format!("pulls/{number}/reviews"), Some("c")),
        b'c' => (format!("pulls/{number}/comments"), None),
        _ => (format!("issues/{number}/comments"), Some("b")),
    };
    let path = format!("/repos/{project}/{what}?per_page={PER_PAGE}&page={at}");
    let answer = host.get(&path).await?;
    let mut all = Vec::new();
    for one in list(&answer.body, PER_PAGE)? {
        // A review without words is only a mark.
        if which == b'b' && one["body"].as_str().unwrap_or_default().is_empty() {
            continue;
        }
        all.push(comment(one, which)?);
    }
    let more = next(&answer.headers, at);
    let letter = if which == b'a' {
        ""
    } else if which == b'b' {
        "b"
    } else {
        "c"
    };
    let after = after.filter(|_| place.kind == ItemKind::Change);
    Ok(Page {
        all,
        next: more
            .map(|at| format!("{letter}{at}"))
            .or(after.map(|letter| format!("{letter}1"))),
    })
}

/// `which` is the letter of its list.
fn comment(one: &Value, which: u8) -> Result<Comment, Problem> {
    let id = need(one["id"].as_u64())?;
    let thread = one["in_reply_to_id"].as_u64().unwrap_or(id);
    Ok(Comment {
        id: format!("{}{id}", char::from(which)),
        author: person(one),
        text: text(&one["body"]),
        at: when(if which == b'b' {
            &one["submitted_at"]
        } else {
            &one["created_at"]
        }),
        path: line(&one["path"]),
        line: one["line"]
            .as_u64()
            .or_else(|| one["original_line"].as_u64()),
        resolved: None,
        thread: format!("{}{thread}", char::from(which)),
    })
}

/// The checks of a commit, and whether some can be missing.
pub async fn checks(
    host: &Host<'_>,
    project: &str,
    commit: &str,
) -> Result<(Vec<Check>, bool), Problem> {
    let path = format!("/repos/{project}/commits/{commit}");
    let (runs, statuses) = (
        format!("{path}/check-runs?per_page=100"),
        format!("{path}/status?per_page=100"),
    );
    let (runs, statuses) = tokio::join!(host.get(&runs), host.get(&statuses));
    let mut all = Vec::new();
    let mut partly = false;
    match runs {
        Ok(answer) => {
            let runs = list(&answer.body["check_runs"], MANY)?;
            partly |= answer.body["total_count"].as_u64() > Some(runs.len() as u64);
            for one in runs {
                all.push(Check {
                    id: need(one["id"].as_u64())?.to_string(),
                    name: need(line(&one["name"]))?,
                    state: run_state(one),
                    url: link(&one["html_url"]),
                    group: line(&one["app"]["name"]),
                });
            }
        }
        // A fine-grained token can't see them. The runs of Actions are most of them.
        Err(Problem::NoRights | Problem::NotFound) => {
            partly = true;
            let path = format!("/repos/{project}/actions/runs?head_sha={commit}&per_page=100");
            let answer = host.get(&path).await?;
            for one in list(&answer.body["workflow_runs"], MANY)? {
                all.push(Check {
                    id: format!("run{}", need(one["id"].as_u64())?),
                    name: need(line(&one["name"]))?,
                    state: run_state(one),
                    url: link(&one["html_url"]),
                    group: Some("GitHub Actions".to_owned()),
                });
            }
        }
        Err(problem) => return Err(problem),
    }
    match statuses {
        Ok(answer) => {
            let statuses = list(&answer.body["statuses"], MANY)?;
            partly |= answer.body["total_count"].as_u64() > Some(statuses.len() as u64);
            for one in statuses {
                all.push(Check {
                    id: format!("status{}", need(one["id"].as_u64())?),
                    name: need(line(&one["context"]))?,
                    state: match one["state"].as_str() {
                        Some("success") => "passed",
                        Some("pending") => "running",
                        _ => "failed",
                    },
                    url: link(&one["target_url"]),
                    group: None,
                });
            }
        }
        Err(Problem::NoRights | Problem::NotFound) => partly = true,
        Err(problem) => return Err(problem),
    }
    Ok((all, partly))
}

fn run_state(one: &Value) -> &'static str {
    match (one["status"].as_str(), one["conclusion"].as_str()) {
        (_, Some("success" | "neutral")) => "passed",
        (_, Some("skipped" | "stale")) => "skipped",
        (_, Some(_)) => "failed",
        (Some("in_progress"), None) => "running",
        _ => "waiting",
    }
}
