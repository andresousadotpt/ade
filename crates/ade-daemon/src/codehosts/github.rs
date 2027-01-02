//! The API of GitHub. Only its REST part is used.

use axum::http::{HeaderMap, HeaderName};
use futures_util::future::join_all;
use jiff::Timestamp;
use serde_json::{Value, json};

use super::About;
use super::diff::{At, Line, lines_of};
use super::read::{
    Approvals, Change, Check, Comment, Detail, FailedRun, Item, ItemKind, MANY, Mine, New,
    NewChange, PER_PAGE, Page, Person, Place, Project, Trust, check_commit, flag, line, lines,
    link, list, need, next, page, project_path, text, time, when,
};
use super::send::{Host, Problem};

/// So many of the checks that failed are asked what went wrong.
const EXPLAINED: usize = 3;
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
        cut: false,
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
        cut: false,
    })
}

pub async fn items(
    host: &Host<'_>,
    project: &str,
    kind: ItemKind,
    at: &str,
) -> Result<Page<Item>, Problem> {
    let mut all = items_at(
        host,
        project,
        kind,
        "state=open&sort=updated",
        PER_PAGE,
        page(at)?,
    )
    .await?;
    // Pull requests are issues too there.
    all.all.retain(|one| one.kind == kind);
    Ok(all)
}

/// Also closed ones, the newest first. The list of issues has the pull requests, too.
pub async fn newest(
    host: &Host<'_>,
    project: &str,
    kind: ItemKind,
    size: usize,
    at: u32,
) -> Result<Page<Item>, Problem> {
    let which = "state=all&sort=created";
    items_at(host, project, kind, which, size, at).await
}

async fn items_at(
    host: &Host<'_>,
    project: &str,
    kind: ItemKind,
    which: &str,
    size: usize,
    at: u32,
) -> Result<Page<Item>, Problem> {
    let what = match kind {
        ItemKind::Issue => "issues",
        ItemKind::Change => "pulls",
    };
    let path = format!("/repos/{project}/{what}?{which}&direction=desc&per_page={size}&page={at}");
    let answer = host.get(&path).await?;
    let all = list(&answer.body, size)?.iter();
    let all = all.map(|one| item(one, project));
    Ok(Page {
        all: all.collect::<Result<_, _>>()?,
        next: next(&answer.headers, at),
        cut: false,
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
        id: one["id"].as_u64(),
        title: need(line(&one["title"]))?,
        state: match need(one["state"].as_str())? {
            "open" => "open",
            _ if merged => "merged",
            _ => "closed",
        },
        draft: flag(&one["draft"]),
        author: person(one),
        created_at: when(&one["created_at"]),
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
/// With `since`, only what was written or changed after that. The reviews always come all.
pub async fn comments(
    host: &Host<'_>,
    place: &Place<'_>,
    at: &str,
    since: Option<i64>,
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
    let since = since.filter(|_| which != b'b').and_then(written);
    let since = since.map(|since| format!("&since={since}"));
    let path = format!(
        "/repos/{project}/{what}?per_page={PER_PAGE}&page={at}{}",
        since.unwrap_or_default()
    );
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
        cut: false,
    })
}

/// The newest comments of a project, or with `lines` those on lines of pull requests.
pub async fn new_comments(
    host: &Host<'_>,
    project: &str,
    lines: bool,
    size: usize,
    at: u32,
) -> Result<Page<New>, Problem> {
    let (what, which) = if lines {
        ("pulls", b'c')
    } else {
        ("issues", b'a')
    };
    let path = format!(
        "/repos/{project}/{what}/comments?sort=created&direction=desc&per_page={size}&page={at}"
    );
    let answer = host.get(&path).await?;
    let all = list(&answer.body, size)?
        .iter()
        .map(|one| -> Result<_, Problem> {
            let about = one["pull_request_url"].as_str();
            let about = need(about.or_else(|| one["issue_url"].as_str()))?;
            let number = about.rsplit('/').next().and_then(|n| n.parse().ok());
            // Nothing else says which of the two it is.
            let of_pull = format!("{WEB}/{project}/pull/").to_lowercase();
            let page = one["html_url"].as_str().unwrap_or_default();
            let is_change = lines || page.to_lowercase().starts_with(&of_pull);
            Ok(New {
                id: need(one["id"].as_u64())?,
                comment: comment(one, which)?,
                kind: if is_change {
                    ItemKind::Change
                } else {
                    ItemKind::Issue
                },
                number: need(number)?,
            })
        });
    Ok(Page {
        all: all.collect::<Result<_, _>>()?,
        next: next(&answer.headers, at),
        cut: false,
    })
}

/// What starts a run only when somebody can write to the project, or to the branch of the request.
/// Anybody can cause the others, such as `issues`, and a run can have their words in its title.
const BY_MEMBERS: [&str; 7] = [
    "push",
    "pull_request",
    "merge_group",
    "schedule",
    "workflow_dispatch",
    "repository_dispatch",
    "release",
];

/// The runs of Actions that failed, the newest first.
pub async fn failed_runs(
    host: &Host<'_>,
    project: &str,
    size: usize,
    at: u32,
) -> Result<Page<FailedRun>, Problem> {
    let path = format!("/repos/{project}/actions/runs?status=failure&per_page={size}&page={at}");
    let answer = host.get(&path).await?;
    let all = list(&answer.body["workflow_runs"], size)?;
    let all = all.iter().map(|one| -> Result<_, Problem> {
        let of = |which: &str| one[which]["full_name"].as_str().map(str::to_lowercase);
        Ok(FailedRun {
            id: format!(
                "{}.{}",
                need(one["id"].as_u64())?,
                one["run_attempt"].as_u64().unwrap_or(1)
            ),
            what: "run of GitHub Actions",
            name: line(&one["name"]),
            title: line(&one["display_title"]),
            branch: line(&one["head_branch"]).unwrap_or_default(),
            commit: need(line(&one["head_sha"]).filter(|commit| check_commit(commit)))?,
            url: link(&one["html_url"]),
            by: line(&one["actor"]["login"]).unwrap_or_else(|| "ghost".to_owned()),
            fork: of("head_repository") != of("repository"),
            by_member: one["event"]
                .as_str()
                .is_some_and(|event| BY_MEMBERS.contains(&event)),
            at: when(&one["updated_at"]),
        })
    });
    Ok(Page {
        all: all.collect::<Result<_, _>>()?,
        next: next(&answer.headers, at),
        cut: false,
    })
}

/// A time as GitHub reads it.
fn written(ms: i64) -> Option<String> {
    let time = Timestamp::from_millisecond(ms).ok()?;
    Some(format!("{time:.0}"))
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
        code: code(one),
    })
}

/// The part of the diff ends with the line that the comment is about. Its numbers are the first ones.
fn code(one: &Value) -> Vec<Line> {
    let Some(diff) = one["diff_hunk"].as_str() else {
        return Vec::new();
    };
    // A comment on the whole file has the start of its diff.
    if one["subject_type"] == "file" {
        return Vec::new();
    }
    let first = one["original_start_line"].as_u64();
    let first = first.map(|line| match one["start_side"].as_str() {
        Some("LEFT") => At::Old(line),
        _ => At::New(line),
    });
    lines_of(diff, first, None)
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
                    took: took(&one["started_at"], &one["completed_at"]),
                    says: says(&one["output"]["title"]).filter(|_| run_state(one) == "failed"),
                    file: None,
                });
            }
            explain(host, project, runs, &mut all).await;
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
                    took: None,
                    says: None,
                    file: None,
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
                    took: None,
                    says: says(&one["description"])
                        .filter(|_| !matches!(one["state"].as_str(), Some("success" | "pending"))),
                    file: None,
                });
            }
        }
        Err(Problem::NoRights | Problem::NotFound) => partly = true,
        Err(problem) => return Err(problem),
    }
    Ok((all, partly))
}

fn took(from: &Value, to: &Value) -> Option<i64> {
    let (from, to) = (when(from), when(to));
    (from > 0 && to >= from).then(|| to - from)
}

/// The first line of it, when it says something.
fn says(value: &Value) -> Option<String> {
    let first = value.as_str()?.trim().lines().next()?;
    line(&first.into()).filter(|text| !text.is_empty())
}

/// Most checks of Actions only say what went wrong in a note to a line of a file. So these are asked for.
/// `all` begins with the same checks as `runs`. Without an answer, nothing is said.
async fn explain(host: &Host<'_>, project: &str, runs: &[Value], all: &mut [Check]) {
    let asked = runs.iter().zip(all).filter(|(run, check)| {
        let notes = run["output"]["annotations_count"].as_u64();
        check.state == "failed" && check.says.is_none() && notes > Some(0)
    });
    join_all(asked.take(EXPLAINED).map(|(_, check)| async {
        let path = format!(
            "/repos/{project}/check-runs/{}/annotations?per_page=20",
            check.id
        );
        let Ok(answer) = host.get(&path).await else {
            return;
        };
        let notes = list(&answer.body, 20).unwrap_or_default();
        // Each job that failed has one about its workflow, such as "Process completed with exit code 1."
        let of_job = |note: &&Value| note["path"].as_str().is_none_or(|path| path == ".github");
        let failed = || {
            notes
                .iter()
                .filter(|note| note["annotation_level"] == "failure")
        };
        let Some(note) = failed().find(|note| !of_job(note)).or(failed().next()) else {
            return;
        };
        check.says = says(&note["title"]).or_else(|| says(&note["message"]));
        check.file = line(&note["path"]).filter(|_| !of_job(&note));
    }))
    .await;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_should_have_whole_seconds() {
        let written = written(1_767_348_000_500).unwrap();
        assert_eq!(written, "2026-01-02T10:00:00Z");
    }
}
