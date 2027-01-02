//! Looks at a request again and again, and tells the agent of a session what is new there.
//! `docs/issues.md` is the contract.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::future::join_all;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::http::{Wrong, ask, bad, unknown};
use super::read::{Check, Comment, Detail, ItemKind, Person, Place, Trust};
use super::send::{Host, Problem};
use super::{Account, Kind, github, gitlab};
use crate::describe::visible_line;
use crate::http::{Failure, read_private};
use crate::news::{self, News};
use crate::outside::{CodeRef, MAX_PARTS, MAX_TEXT, MAX_TITLE, Outside, Part, clean};
use crate::store::now_ms;
use crate::{App, far, log};

const MAX_WATCHES: usize = 10;
/// Pages of comments. The newest ones are at the end.
const MOST_PAGES: usize = 40;
/// Something can wait for a click forever.
const LONGEST_CHECKS: i64 = 15 * 60 * 1000;
const DAY: i64 = 24 * 60 * 60 * 1000;
const QUIET: i64 = 7 * DAY;
const MOST_A_DAY: usize = 10;
/// The longest wait until the next look, because a computer that slept has another time.
const LOOK: Duration = Duration::from_secs(30);
const CUT: &str = "\n[ADE left out the rest]";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Ended {
    Merged,
    Closed,
    /// Nothing happened for a long time.
    Quiet,
    Settled,
    /// The session, or the whole server.
    Gone,
    /// The user disconnected it.
    Account,
}

/// What the app shows.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Watch {
    id: String,
    session: String,
    /// Nothing for this server.
    machine: Option<String>,
    item: CodeRef,
    account: String,
    /// Also comments of people outside the project.
    everyone: bool,
    since: i64,
    looked_at: Option<i64>,
    told_at: Option<i64>,
    /// So many comments did not go to the agent.
    others: usize,
    problem: Option<String>,
    ended: Option<Ended>,
}

/// What was there before, or went to the agent.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Seen {
    comments: BTreeSet<String>,
    /// Those that only the user hears of.
    others: BTreeSet<String>,
    /// The comments were read when the request looked like this.
    updated_at: i64,
    commit: String,
    checks: BTreeSet<String>,
    failing_since: Option<i64>,
    conflicts: bool,
    /// When the last messages went.
    sent: Vec<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Saved {
    watch: Watch,
    seen: Seen,
}

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/code/watches", get(watches).post(start))
        .route("/code/watches/{id}/stop", post(stop))
}

// ---- What is saved ----

async fn all(app: &App) -> Result<Vec<Saved>> {
    let read = |conn: &Connection| {
        let mut query = conn.prepare_cached("SELECT json FROM code_watches ORDER BY num")?;
        let all = query.query_map([], |row| row.get::<_, String>(0))?;
        all.map(|json| Ok(serde_json::from_str(&json?)?)).collect()
    };
    app.store.read(read).await
}

/// Only while it is still there. The user can have stopped it meanwhile.
async fn save(app: &App, saved: &Saved) -> Result<()> {
    let (id, json) = (saved.watch.id.clone(), serde_json::to_string(saved)?);
    let write = move |conn: &Connection| {
        let sql = "UPDATE code_watches SET json = ?2 WHERE id = ?1";
        Ok(conn.execute(sql, params![id, json])?)
    };
    app.store.write(write)?.await.context("not saved")??;
    Ok(())
}

async fn is_there(app: &App, id: &str) -> Result<bool> {
    let id = id.to_owned();
    let find = move |conn: &Connection| {
        let sql = "SELECT 1 FROM code_watches WHERE id = ?1";
        let found = conn.query_row(sql, [id], |_| Ok(())).optional()?;
        Ok(found.is_some())
    };
    app.store.read(find).await
}

// ---- What the app asks ----

async fn watches(State(app): State<Arc<App>>) -> Result<Json<Value>, Wrong> {
    let all = all(&app).await?;
    let all: Vec<_> = all.into_iter().map(|one| one.watch).collect();
    Ok(Json(json!({ "watches": all })))
}

#[derive(Deserialize)]
struct Wanted {
    session: String,
    machine: Option<String>,
    account: String,
    project: String,
    number: u64,
    #[serde(default)]
    everyone: bool,
}

async fn start(State(app): State<Arc<App>>, body: Body) -> Result<Json<Value>, Wrong> {
    let wanted: Wanted = read_private(body).await?;
    let mut account = app.code_hosts.account(&wanted.account).await?;
    let account = account.take().ok_or_else(unknown)?;
    let watch = Watch {
        id: crate::random_id(),
        session: wanted.session,
        machine: wanted.machine,
        item: CodeRef {
            app: account.kind,
            address: account.address,
            project: wanted.project,
            kind: ItemKind::Change,
            number: wanted.number,
        },
        account: account.id,
        everyone: wanted.everyone,
        since: now_ms(),
        looked_at: None,
        told_at: None,
        others: 0,
        problem: None,
        ended: None,
    };
    watch.item.check().map_err(|words| bad(&words))?;
    tell(&app, &watch, None).await.map_err(|failure| {
        let text = "ADE knows no such session there, or that ADE is too old for this";
        match failure.0 {
            StatusCode::NOT_FOUND => Failure(StatusCode::NOT_FOUND, text.to_owned()),
            _ => failure,
        }
    })?;
    let seen = Seen::default();
    let found = ask(&app, &watch.account, async |host, _| {
        read(host, &watch.item, &seen).await
    });
    let found = found.await?;
    if found.detail.item.state != "open" {
        return Err(bad("This request is not open any more"));
    }
    let seen = Seen {
        comments: found.comments.into_iter().map(|one| one.id).collect(),
        updated_at: found.detail.item.updated_at,
        ..seen
    };
    let shown = json!({ "watch": watch });
    let _one = app.code_hosts.changing.lock().await;
    let others = all(&app).await?;
    let same = |one: &Watch| one.session == watch.session && one.machine == watch.machine;
    let many = others.iter().map(|one| &one.watch);
    let many = many.filter(|one| one.ended.is_none() && !same(one)).count();
    if many >= MAX_WATCHES {
        let words = format!("ADE watches at most {MAX_WATCHES} requests at a time");
        return Err(bad(&words));
    }
    let old: Vec<_> = others.iter().filter(|one| same(&one.watch)).collect();
    let old: Vec<_> = old.into_iter().map(|one| one.watch.id.clone()).collect();
    let (id, json) = (watch.id.clone(), json!(Saved { watch, seen }).to_string());
    let write = move |conn: &Connection| {
        for old in old {
            conn.execute("DELETE FROM code_watches WHERE id = ?1", [old])?;
        }
        let sql = "INSERT INTO code_watches (id, json) VALUES (?1, ?2)";
        Ok(conn.execute(sql, params![id, json])?)
    };
    app.store.write(write)?.await.context("not saved")??;
    app.code_hosts.changed();
    app.code_hosts.watching.notify_one();
    Ok(Json(shown))
}

async fn stop(State(app): State<Arc<App>>, Path(id): Path<String>) -> Result<Json<Value>, Wrong> {
    let delete = move |conn: &Connection| {
        Ok(conn.execute("DELETE FROM code_watches WHERE id = ?1", [id])? > 0)
    };
    if !app.store.write(delete)?.await.context("not saved")?? {
        return Err(Failure(StatusCode::NOT_FOUND, "unknown watch".to_owned()).into());
    }
    app.code_hosts.changed();
    Ok(Json(json!({ "ok": true })))
}

// ---- Looking ----

/// `every` is the time between two looks at one request.
pub async fn run(app: Arc<App>, every: Duration) {
    loop {
        let next = match look_at_all(&app, every).await {
            Ok(next) => next,
            Err(error) => {
                log(format_args!("cannot read what to watch: {error:#}"));
                Some(LOOK)
            }
        };
        let wait = async {
            match next {
                Some(next) => tokio::time::sleep(next.min(LOOK)).await,
                // There is nothing, until the user wants it.
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            () = app.stop.cancelled() => return,
            () = app.code_hosts.watching.notified() => {}
            () = wait => {}
        }
    }
}

/// Says when the next one is due.
async fn look_at_all(app: &App, every: Duration) -> Result<Option<Duration>> {
    let every = i64::try_from(every.as_millis())?;
    let mut all = all(app).await?;
    all.retain(|one| one.watch.ended.is_none());
    let now = now_ms();
    let left = |one: &Saved| one.watch.looked_at.map_or(0, |at| at + every - now);
    let (due, later): (Vec<_>, Vec<_>) = all.into_iter().partition(|one| left(one) <= 0);
    let mut next = later.iter().map(left).min();
    for result in join_all(due.into_iter().map(|one| look(app, one))).await {
        if result? {
            next = Some(next.map_or(every, |next| next.min(every)));
        }
    }
    let next = next.map(|next| Duration::from_millis(u64::try_from(next).unwrap_or_default()));
    Ok(next)
}

/// Whether it goes on.
async fn look(app: &App, mut saved: Saved) -> Result<bool> {
    let before = json!(saved.watch);
    let now = now_ms();
    let problem = match step(app, &mut saved, now).await {
        Ok(()) => None,
        Err(Stop::Wait(words)) => Some(words),
        Err(Stop::End(ended)) => {
            saved.watch.ended = Some(ended);
            None
        }
    };
    saved.watch.problem = problem;
    saved.watch.others = saved.seen.others.len();
    let same = json!(saved.watch) == before;
    saved.watch.looked_at = Some(now);
    save(app, &saved).await?;
    // The time of the last look alone is no reason to ask for it all.
    if !same || before["lookedAt"].is_null() {
        app.code_hosts.changed();
    }
    Ok(saved.watch.ended.is_none())
}

enum Stop {
    /// Why it goes no further this time.
    Wait(String),
    End(Ended),
}

impl From<Wrong> for Stop {
    fn from(wrong: Wrong) -> Self {
        Self::Wait(wrong.words())
    }
}

impl From<anyhow::Error> for Stop {
    fn from(error: anyhow::Error) -> Self {
        Wrong::from(error).into()
    }
}

impl From<Failure> for Stop {
    fn from(Failure(status, words): Failure) -> Self {
        match status {
            StatusCode::GONE => Self::End(Ended::Settled),
            StatusCode::NOT_FOUND => Self::End(Ended::Gone),
            // They can be of another server.
            _ => Self::Wait(visible_line(&words).chars().take(300).collect()),
        }
    }
}

async fn step(app: &App, saved: &mut Saved, now: i64) -> Result<(), Stop> {
    let Saved { watch, seen } = saved;
    tell(app, watch, None).await?;
    let account = app.code_hosts.account(&watch.account).await?;
    let account = account.ok_or(Stop::End(Ended::Account))?;
    let found = ask(app, &watch.account, async |host, _| {
        read(host, &watch.item, seen).await
    });
    let found = found.await?;
    match found.detail.item.state {
        "open" => {}
        "merged" => return Err(Stop::End(Ended::Merged)),
        _ => return Err(Stop::End(Ended::Closed)),
    }
    let (fresh, after) = compare(watch, seen, &found, &account, now);
    let Some(fresh) = fresh else {
        *seen = after;
        let last = watch.told_at.unwrap_or(watch.since);
        let is_quiet = now - last > QUIET;
        return if is_quiet {
            Err(Stop::End(Ended::Quiet))
        } else {
            Ok(())
        };
    };
    seen.others.clone_from(&after.others);
    if seen.sent.len() >= MOST_A_DAY && seen.sent[seen.sent.len() - MOST_A_DAY] > now - DAY {
        let words = format!("The agent got {MOST_A_DAY} messages in 24 hours. ADE waits");
        return Err(Stop::Wait(words));
    }
    // The user can have stopped it during the questions.
    if !is_there(app, &watch.id).await? {
        return Ok(());
    }
    tell(app, watch, Some(fresh)).await?;
    *seen = after;
    seen.sent.retain(|at| *at > now - DAY);
    seen.sent.push(now);
    watch.told_at = Some(now);
    Ok(())
}

/// Gives the news to the server of the session. Without any, it only says if it would take some.
async fn tell(app: &App, watch: &Watch, news: Option<News>) -> Result<(), Failure> {
    let news = news.unwrap_or_default();
    let Some(machine) = &watch.machine else {
        return news::take(app, &watch.session, news).await;
    };
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"-_".contains(&byte);
    if watch.session.is_empty() || !watch.session.bytes().all(plain) {
        return Err(crate::http::not_found("session"));
    }
    let target = format!("/sessions/{}/news", watch.session);
    let body = serde_json::to_vec(&news).context("news as JSON")?;
    let _: Value = far::small_post(app, machine, target, body.into()).await?;
    Ok(())
}

struct Found {
    detail: Detail,
    /// Nothing when none can be new.
    comments: Vec<Comment>,
    checks: Vec<Check>,
}

async fn read(host: &Host<'_>, item: &CodeRef, seen: &Seen) -> Result<Found, Problem> {
    super::http::good_project(host.target.kind, &item.project)?;
    let place = Place {
        project: &item.project,
        kind: ItemKind::Change,
        number: item.number,
    };
    let is_github = host.target.kind == Kind::Github;
    let detail = match is_github {
        true => github::detail(host, &place).await,
        false => gitlab::detail(host, &place).await,
    }?;
    let mut found = Found {
        comments: Vec::new(),
        checks: Vec::new(),
        detail,
    };
    let change = found.detail.change.as_ref().ok_or(Problem::Strange)?;
    if found.detail.item.state != "open" {
        return Ok(found);
    }
    found.checks = match is_github {
        true => github::checks(host, &item.project, &change.commit).await,
        false => gitlab::checks(host, &item.project, item.number).await,
    }?
    .0;
    if found.detail.item.updated_at != seen.updated_at {
        let mut at = Some("1".to_owned());
        for _ in 0..MOST_PAGES {
            let Some(page) = at else {
                break;
            };
            let page = match is_github {
                true => github::comments(host, &place, &page).await,
                false => gitlab::comments(host, &place, &page).await,
            }?;
            found.comments.extend(page.all);
            at = page.next;
        }
    }
    Ok(found)
}

/// What the agent should hear, if anything, and what was seen when it has.
fn compare(
    watch: &Watch,
    seen: &Seen,
    found: &Found,
    account: &Account,
    now: i64,
) -> (Option<News>, Seen) {
    let mut after = seen.clone();
    let mut parts = Parts::new(&found.detail, &watch.item);
    let Some(change) = &found.detail.change else {
        return (None, after);
    };
    if after.commit != change.commit {
        after.commit.clone_from(&change.commit);
        after.checks.clear();
        after.failing_since = None;
    }

    let has_conflicts = change.merge == "conflicts";
    let conflicts = has_conflicts && !seen.conflicts;
    if has_conflicts || matches!(change.merge, "ready" | "blocked") {
        after.conflicts = has_conflicts;
    }
    if conflicts {
        parts.first.push_str("\nIt has conflicts with that branch.");
    }

    let failed = found.checks.iter();
    let failed: Vec<_> = failed.filter(|one| one.state == "failed").collect();
    let runs = |one: &Check| matches!(one.state, "running" | "waiting");
    after.failing_since = match failed.is_empty() {
        true => None,
        false => after.failing_since.or(Some(now)),
    };
    let is_late = after
        .failing_since
        .is_some_and(|at| now - at > LONGEST_CHECKS);
    let mut checks = 0;
    if is_late || !found.checks.iter().any(runs) {
        let fresh = failed.iter().filter(|one| !after.checks.contains(&one.id));
        let fresh: Vec<_> = fresh.copied().collect();
        if !fresh.is_empty() && parts.add(None, "Checks that failed", &check_lines(&fresh)) {
            checks = fresh.len();
            after.checks.extend(fresh.iter().map(|one| one.id.clone()));
        }
    }

    let mut comments = 0;
    let mut is_full = false;
    for one in &found.comments {
        if seen.comments.contains(&one.id) || seen.others.contains(&one.id) {
            continue;
        }
        let is_own = one.author.login.eq_ignore_ascii_case(&account.login);
        let is_over = one.resolved == Some(true) || one.text.trim().is_empty();
        if is_own || is_over {
            after.comments.insert(one.id.clone());
        } else if one.author.trust != Trust::Inside && !watch.everyone {
            after.others.insert(one.id.clone());
        } else if !is_full {
            if parts.add(Some(&one.id), &heading(one), &one.text) {
                comments += 1;
                after.comments.insert(one.id.clone());
            } else {
                // The next message begins with it.
                is_full = true;
            }
        }
    }
    if !is_full {
        after.updated_at = found.detail.item.updated_at;
    }
    if comments == 0 && checks == 0 && !conflicts {
        return (None, after);
    }
    let news = News {
        outside: Some(parts.outside(&watch.item)),
        comments,
        checks,
        conflicts,
    };
    (Some(news), after)
}

fn who(person: &Person) -> String {
    let trust = match person.trust {
        Trust::Inside => "member of the project",
        Trust::Outside => "not a member of the project",
        Trust::Unknown => "ADE can't tell whether this is a member",
    };
    format!("by {} ({trust})", person.login)
}

fn heading(comment: &Comment) -> String {
    let place = match (&comment.path, comment.line) {
        (Some(path), Some(line)) => format!(", on {path} line {line}"),
        (Some(path), None) => format!(", on {path}"),
        _ => String::new(),
    };
    format!("{}{place}", who(&comment.author))
}

fn check_lines(checks: &[&Check]) -> String {
    let line = |check: &&Check| {
        let says = [check.says.as_deref(), check.file.as_deref()];
        let says: Vec<_> = says.into_iter().flatten().collect();
        let mut words = vec![check.name.clone()];
        words.splice(0..0, check.group.clone());
        if !says.is_empty() {
            words.push(says.join(", "));
        }
        let url = check.url.as_ref().map(|url| format!(" ({url})"));
        format!("- {}{}", words.join(": "), url.unwrap_or_default())
    };
    let lines: Vec<_> = checks.iter().map(line).collect();
    lines.join("\n")
}

/// The parts of one message, as long as there is room.
struct Parts {
    title: String,
    first: String,
    more: Vec<Part>,
    room: usize,
}

impl Parts {
    fn new(detail: &Detail, item: &CodeRef) -> Self {
        let name = match item.app {
            Kind::Github => "Pull request",
            Kind::Gitlab => "Merge request",
        };
        let sign = match item.app {
            Kind::Github => '#',
            Kind::Gitlab => '!',
        };
        let title = format!("{name} {}{sign}{}", item.project, item.number);
        let mut first = format!("Title: {}", one_line(&detail.item.title));
        if let Some(change) = &detail.change {
            first.push_str(&format!(
                "\nBranch: {}, into {}\nLast commit: {}",
                one_line(&change.from),
                one_line(&change.to),
                change.commit
            ));
        }
        Self {
            title: cut_title(&title),
            room: MAX_TEXT - MAX_TITLE - first.len() - 1024,
            first,
            more: Vec::new(),
        }
    }

    /// False when it has to wait for the next message. A single one that is too long is cut.
    fn add(&mut self, id: Option<&str>, title: &str, text: &str) -> bool {
        let (title, mut text) = (cut_title(title), clean(text));
        let most = self.room.saturating_sub(title.len() + CUT.len());
        if self.more.len() + 1 >= MAX_PARTS || (text.len() > most && !self.more.is_empty()) {
            return false;
        }
        if text.len() > most {
            text.truncate(text.floor_char_boundary(most));
            text.push_str(CUT);
        }
        self.room = self.room.saturating_sub(title.len() + text.len());
        self.more.push(Part {
            id: id.map(str::to_owned),
            title,
            text,
        });
        true
    }

    fn outside(self, item: &CodeRef) -> Outside {
        let mut parts = vec![Part {
            id: None,
            title: self.title,
            text: self.first,
        }];
        parts.extend(self.more);
        Outside {
            item: item.clone(),
            parts,
        }
    }
}

fn one_line(text: &str) -> String {
    let words: Vec<_> = text.split_whitespace().collect();
    clean(&words.join(" "))
}

fn cut_title(text: &str) -> String {
    one_line(text).chars().take(MAX_TITLE - 1).collect()
}
