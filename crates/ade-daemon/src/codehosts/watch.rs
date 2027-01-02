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
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::http::{Wrong, ask, bad, unknown};
use super::read::{Check, Comment, Detail, ItemKind, Person, Place, Trust};
use super::send::{Host, Problem};
use super::{Kind, github, gitlab};
use crate::describe::visible_line;
use crate::http::{Failure, read_private};
use crate::news::{self, News};
use crate::outside::{CodeRef, MAX_PARTS, MAX_TEXT, MAX_TITLE, Outside, Part, clean};
use crate::store::now_ms;
use crate::{App, far, log, schedules};

const MAX_WATCHES: usize = 10;
/// Pages of each list of comments. The newest ones are at the end.
const MOST_PAGES: usize = 40;
/// A time at a code host has whole seconds, and not each of its computers knows the same at once.
/// So the comments of this long are read again.
const AGAIN: i64 = 5 * 60 * 1000;
/// Something can wait for a click forever.
const LONGEST_CHECKS: i64 = 15 * 60 * 1000;
const DAY: i64 = 24 * 60 * 60 * 1000;
const QUIET: i64 = 7 * DAY;
/// The longest wait until the next look, because a computer that slept has another time.
const LOOK: Duration = Duration::from_secs(30);
const CUT: &str = "\n[ADE left out the rest]";
const UNREAD: &str = "It has more comments than ADE can read. Look at its page, too";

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
    /// Something else has its name now.
    Replaced,
    /// This is a copy of the data, and the first one goes on.
    Copied,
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
#[serde(default)]
struct Seen {
    /// The id of the request at its code host.
    request: Option<u64>,
    /// When the request had changed for the last time before the start.
    from: i64,
    comments: BTreeSet<String>,
    /// Those that only the user hears of.
    others: BTreeSet<String>,
    /// The comments were read when the request looked like this.
    updated_at: i64,
    /// When ADE saw that.
    changed_at: i64,
    /// There were more comments than ADE reads.
    unread: bool,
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
    /// It went out, and nobody knows if it arrived. So exactly this goes again.
    #[serde(default)]
    going: Option<Going>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Going {
    news: News,
    after: Seen,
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

/// False when it is not there any more. The user can have stopped it meanwhile.
async fn save(app: &App, saved: &Saved) -> Result<bool> {
    let (id, json) = (saved.watch.id.clone(), serde_json::to_string(saved)?);
    let write = move |conn: &Connection| {
        let sql = "UPDATE code_watches SET json = ?2 WHERE id = ?1";
        Ok(conn.execute(sql, params![id, json])? > 0)
    };
    app.store.write(write)?.await.context("not saved")?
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
        read(host, &watch.item, &seen, now_ms()).await
    });
    let found = found.await?;
    if found.detail.item.state != "open" {
        return Err(bad("This request is not open any more"));
    }
    let seen = Seen {
        request: found.detail.item.id,
        from: found.detail.item.updated_at,
        comments: found.comments.into_iter().map(|one| one.id).collect(),
        updated_at: found.detail.item.updated_at,
        changed_at: now_ms(),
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
    let (id, json) = (
        watch.id.clone(),
        json!(Saved {
            watch,
            seen,
            going: None,
        })
        .to_string(),
    );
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
        // One slow answer does not keep the others from theirs.
        let (here, there) = tokio::join!(
            look_at_all(&app, every),
            schedules::look_at_all(&app, every)
        );
        let next = [here, there].into_iter().filter_map(|next| {
            next.unwrap_or_else(|error| {
                log(format_args!("cannot read what to watch: {error:#}"));
                Some(LOOK)
            })
        });
        let next = next.min();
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
    // One in the future is from a clock that was wrong.
    let looked = |one: &Saved| one.watch.looked_at.filter(|at| *at <= now);
    let left = |one: &Saved| looked(one).map_or(0, |at| at + every - now);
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
    let mut has_news = false;
    let result = step(app, &mut saved, now, &mut has_news).await;
    let last = saved.watch.told_at.unwrap_or(saved.watch.since).min(now);
    let problem = match result {
        Err(Stop::End(ended)) => {
            saved.watch.ended = Some(ended);
            None
        }
        // Also when nobody can look any more.
        _ if !has_news && now - last > QUIET => {
            saved.watch.ended = Some(Ended::Quiet);
            None
        }
        Ok(()) => saved.seen.unread.then(|| UNREAD.to_owned()),
        Err(Stop::Wait(words)) => Some(words),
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

async fn step(app: &App, saved: &mut Saved, now: i64, has_news: &mut bool) -> Result<(), Stop> {
    if saved.going.is_some() {
        return send(app, saved, now).await;
    }
    let Saved { watch, seen, going } = saved;
    tell(app, watch, None).await?;
    let account = app.code_hosts.account(&watch.account).await?;
    account.ok_or(Stop::End(Ended::Account))?;
    let found = ask(app, &watch.account, async |host, _| {
        read(host, &watch.item, seen, now).await
    });
    let found = found.await?;
    let is_other = |id| seen.request.is_some_and(|before| before != id);
    if found.detail.item.id.is_some_and(is_other) {
        return Err(Stop::End(Ended::Replaced));
    }
    match found.detail.item.state {
        "open" => {}
        "merged" => return Err(Stop::End(Ended::Merged)),
        _ => return Err(Stop::End(Ended::Closed)),
    }
    let (fresh, mut after) = compare(watch, seen, &found, now);
    let Some(news) = fresh else {
        *seen = after;
        return Ok(());
    };
    *has_news = true;
    seen.others.clone_from(&after.others);
    after.sent.retain(|at| (now - DAY..=now).contains(at));
    if after.sent.len() >= news::MOST_A_DAY {
        let most = news::MOST_A_DAY;
        let words = format!("The agent got {most} messages in 24 hours. ADE waits");
        return Err(Stop::Wait(words));
    }
    after.sent.push(now);
    *going = Some(Going { news, after });
    send(app, saved, now).await
}

/// Sends what is noted as on its way, until the answer is clear.
async fn send(app: &App, saved: &mut Saved, now: i64) -> Result<(), Stop> {
    // The user can have stopped it or disconnected the account during the questions.
    if !save(app, saved).await? {
        return Ok(());
    }
    let account = app.code_hosts.account(&saved.watch.account).await?;
    account.ok_or(Stop::End(Ended::Account))?;
    let Some(Going { news, after }) = &saved.going else {
        return Ok(());
    };
    match tell(app, &saved.watch, Some(news)).await {
        Ok(()) => {
            saved.seen = after.clone();
            saved.watch.told_at = Some(now);
            saved.going = None;
            Ok(())
        }
        Err(failure) => {
            if failure.0.is_client_error() {
                // It did not arrive. The next message can have more in it.
                saved.going = None;
            }
            Err(failure.into())
        }
    }
}

/// Gives the news to the server of the session. Without any, it only says if it would take some.
async fn tell(app: &App, watch: &Watch, news: Option<&News>) -> Result<(), Failure> {
    let news = news.cloned().unwrap_or_default();
    let Some(machine) = &watch.machine else {
        return news::take(app, &watch.session, news).await;
    };
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"-_".contains(&byte);
    if watch.session.is_empty() || !watch.session.bytes().all(plain) {
        return Err(crate::http::not_found("session"));
    }
    let target = format!("/sessions/{}/news", watch.session);
    let body = serde_json::to_vec(&news).context("news as JSON")?;
    let told = far::small_post(app, machine, target, body.into()).await;
    let Err(Failure(status, words)) = told.map(|_: Value| ()) else {
        return Ok(());
    };
    if matches!(status, StatusCode::CONFLICT | StatusCode::BAD_REQUEST) {
        let name = app.shared.name_of(machine).await.ok().flatten();
        let name = name.unwrap_or_else(|| "The other server".to_owned());
        return Err(Failure(status, format!("{name} says: {words}")));
    }
    Err(Failure(status, words))
}

struct Found {
    detail: Detail,
    /// Nothing when none can be new.
    comments: Vec<Comment>,
    /// How the account is called now.
    login: String,
    /// Some comments could not be read.
    unread: bool,
    checks: Vec<Check>,
}

async fn read(host: &Host<'_>, item: &CodeRef, seen: &Seen, now: i64) -> Result<Found, Problem> {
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
        login: String::new(),
        unread: seen.unread,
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
    let updated_at = found.detail.item.updated_at;
    let is_recent = (0..AGAIN).contains(&(now - seen.changed_at));
    if updated_at == seen.updated_at && !is_recent {
        return Ok(found);
    }
    // Those from before the start are not new, whatever they are.
    let last = if seen.from == 0 {
        updated_at
    } else {
        seen.updated_at
    };
    let since = Some(last - AGAIN).filter(|since| *since > 0);
    found.unread = false;
    let (mut at, mut pages) = (Some("1".to_owned()), 0);
    while let Some(page) = at {
        let read = match is_github {
            true => github::comments(host, &place, &page, since).await,
            false => gitlab::comments(host, &place, &page).await,
        }?;
        found.comments.extend(read.all);
        found.unread |= read.cut;
        // GitHub has three lists.
        let list = |page: &str| page.chars().next().filter(char::is_ascii_alphabetic);
        let is_next = |next: &String| list(next) != list(&page);
        pages = if read.next.as_ref().is_some_and(is_next) {
            0
        } else {
            pages + 1
        };
        at = read.next;
        if pages >= MOST_PAGES && at.is_some() {
            found.unread = true;
            at = match list(&page) {
                _ if !is_github => None,
                None => Some("b1".to_owned()),
                Some('b') => Some("c1".to_owned()),
                Some(_) => None,
            };
            pages = 0;
        }
    }
    if !found.comments.is_empty() {
        found.login = match is_github {
            true => github::about(host).await,
            false => gitlab::about(host).await,
        }?
        .login;
    }
    Ok(found)
}

/// What the agent should hear, if anything, and what was seen when it has.
fn compare(watch: &Watch, seen: &Seen, found: &Found, now: i64) -> (Option<News>, Seen) {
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
        false => after
            .failing_since
            .map_or(Some(now), |at| Some(at.min(now))),
    };
    let is_late = after
        .failing_since
        .is_some_and(|at| now - at > LONGEST_CHECKS);
    let mut checks = 0;
    if is_late || !found.checks.iter().any(runs) {
        let fresh = failed.iter().filter(|one| !after.checks.contains(&one.id));
        let fresh: Vec<_> = fresh.copied().collect();
        // Whoever wrote that code chooses what they say.
        let title = match change.fork {
            true => "Checks that failed, of code from another project",
            false => "Checks that failed",
        };
        if !fresh.is_empty() && parts.add(None, title, &check_lines(&fresh)) {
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
        if (1..seen.from - AGAIN).contains(&one.at) {
            // It was there before the start, and somebody changed it.
            continue;
        }
        let is_own = one.author.login.eq_ignore_ascii_case(&found.login);
        let is_over = one.resolved == Some(true) || clean(&one.text).is_empty();
        if is_own || is_over {
            after.comments.insert(one.id.clone());
        } else if one.author.trust != Trust::Inside && !watch.everyone {
            after.others.insert(one.id.clone());
        } else if !is_full {
            if parts.add(Some(&one.id), &who(&one.author), &with_place(one)) {
                comments += 1;
                after.comments.insert(one.id.clone());
            } else {
                // The next message begins with it.
                is_full = true;
            }
        }
    }
    after.unread = found.unread;
    if !is_full && after.updated_at != found.detail.item.updated_at {
        after.updated_at = found.detail.item.updated_at;
        after.changed_at = now;
    }
    if comments == 0 && checks == 0 && !conflicts {
        return (None, after);
    }
    let news = News {
        outside: Some(parts.outside(Some(&watch.item))),
        comments,
        checks,
        conflicts,
    };
    (Some(news), after)
}

pub fn who(person: &Person) -> String {
    let trust = match person.trust {
        Trust::Inside => "member of the project",
        Trust::Outside => "not a member of the project",
        Trust::Unknown => "ADE can't tell whether this is a member",
    };
    format!("by {} ({trust})", person.login)
}

/// What it is about stands in the text, because others choose the names of files. ADE alone says what
/// is in a title.
pub fn with_place(comment: &Comment) -> String {
    let Some(path) = &comment.path else {
        return comment.text.clone();
    };
    let line = comment.line.map(|line| format!(", line {line}"));
    let line = line.unwrap_or_default();
    format!("About {}{line}:\n\n{}", one_line(path), comment.text)
}

pub fn check_lines(checks: &[&Check]) -> String {
    let line = |check: &&Check| {
        let says = [check.says.as_deref(), check.file.as_deref()];
        let says: Vec<_> = says.into_iter().flatten().map(one_line).collect();
        let mut words = vec![one_line(&check.name)];
        words.splice(0..0, check.group.as_deref().map(one_line));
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
pub struct Parts {
    title: String,
    first: String,
    more: Vec<Part>,
    room: usize,
}

/// "Issue acme/storefront#94"
pub fn name_of(item: &CodeRef) -> String {
    let (name, sign) = match (item.kind, item.app) {
        (ItemKind::Issue, _) => ("Issue", '#'),
        (ItemKind::Change, Kind::Github) => ("Pull request", '#'),
        (ItemKind::Change, Kind::Gitlab) => ("Merge request", '!'),
    };
    format!("{name} {}{sign}{}", item.project, item.number)
}

impl Parts {
    pub fn new(detail: &Detail, item: &CodeRef) -> Self {
        let author = who(&detail.item.author);
        let title = format!("{}, {author}", name_of(item));
        let mut first = format!("Title: {}", one_line(&detail.item.title));
        if let Some(change) = &detail.change {
            first.push_str(&format!(
                "\nBranch: {}{}, into {}\nLast commit: {}",
                one_line(&change.from),
                if change.fork {
                    " in another project"
                } else {
                    ""
                },
                one_line(&change.to),
                change.commit
            ));
        }
        Self::with(&title, first)
    }

    /// `first` is already on lines of its own, and clean.
    pub fn with(title: &str, first: String) -> Self {
        Self {
            title: cut_title(title),
            room: MAX_TEXT - MAX_TITLE - first.len() - 1024,
            first,
            more: Vec::new(),
        }
    }

    /// False when it has to wait for the next message. A single one that is too long is cut.
    pub fn add(&mut self, id: Option<&str>, title: &str, text: &str) -> bool {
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

    pub fn outside(self, item: Option<&CodeRef>) -> Outside {
        let mut parts = vec![Part {
            id: None,
            title: self.title,
            text: self.first,
        }];
        parts.extend(self.more);
        Outside {
            item: item.cloned(),
            parts,
        }
    }
}

pub fn one_line(text: &str) -> String {
    let words: Vec<_> = text.split_whitespace().collect();
    clean(&words.join(" "))
}

fn cut_title(text: &str) -> String {
    one_line(text).chars().take(MAX_TITLE - 1).collect()
}
