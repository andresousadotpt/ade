//! What is new in a whole project: an issue, a request, a comment, or checks that failed. A schedule
//! can start with it. `docs/schedules.md` is the contract.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::read::{
    Comment, Detail, FailedRun, Item, ItemKind, New, PER_PAGE, Person, Place, Trust,
};
use super::send::{Host, Problem};
use super::watch::{Parts, check_lines, name_of, one_line, who, with_place};
use super::{Kind, github, gitlab};
use crate::outside::{CodeRef, Outside};

/// Of each list, in one look.
const MAX_PAGES: usize = 5;
/// Others could make thousands of them at once.
const MAX_EVENTS: usize = 20;
/// Each of them is a question to the code host, also when it then starts nothing.
const MAX_ASKED: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum What {
    Issue,
    Change,
    Comment,
    Check,
}

pub struct Wanted<'a> {
    pub project: &'a str,
    pub what: &'a [What],
    /// Also from people outside the project.
    pub everyone: bool,
}

/// The newest ones that were there at the last look. Nothing before the first look.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Seen {
    issue: Option<u64>,
    change: Option<u64>,
    comment: Option<u64>,
    /// On GitHub, these have numbers of their own.
    line: Option<u64>,
    checks: Option<BTreeSet<String>>,
    /// When the newest run that failed had changed for the last time before the start.
    from: i64,
}

/// Something that can start a run.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Event {
    /// The same one has the same name.
    pub name: String,
    /// For people, in words of ADE. None: there is nothing to say about it.
    pub about: Option<String>,
    /// What can stand in the task.
    pub values: BTreeMap<String, String>,
    pub outside: Outside,
}

#[derive(Debug, Default)]
pub struct Look {
    pub seen: Seen,
    /// The oldest first.
    pub events: Vec<Event>,
    /// What it was, and why it starts nothing.
    pub refused: Vec<(Option<String>, String)>,
    /// From the first look: the newest thing that was there, to try it out.
    pub sample: Option<Event>,
}

enum Raw {
    Item(Item),
    Comment(New),
    Run(FailedRun),
}

impl Raw {
    fn at(&self) -> i64 {
        match self {
            Self::Item(item) => item.created_at,
            Self::Comment(new) => new.comment.at,
            Self::Run(run) => run.at,
        }
    }

    /// The newest one of a list has the highest. Runs have none.
    fn number(&self) -> u64 {
        match self {
            Self::Item(item) => item.number,
            Self::Comment(new) => new.id,
            Self::Run(_) => 0,
        }
    }
}

/// Reads what is newer than `seen`. Without any, it only notes what is there.
pub async fn look(host: &Host<'_>, wanted: &Wanted<'_>, seen: &Seen) -> Result<Look, Problem> {
    super::http::good_project(host.target.kind, wanted.project)?;
    let is_first = *seen == Seen::default();
    let (mut raws, seen) = read(host, wanted, seen).await?;
    // ADE writes with this account. So a run could start the next one. It can have a new name.
    if raws.iter().any(|raw| matches!(raw, Raw::Comment(_))) {
        let about = match host.target.kind {
            Kind::Github => github::about(host).await,
            Kind::Gitlab => gitlab::about(host).await,
        }?;
        let own = [Some(about.login.as_str()), host.target.login.as_deref()];
        let is_own = |new: &New| {
            let login = &new.comment.author.login;
            own.iter()
                .flatten()
                .any(|own| own.eq_ignore_ascii_case(login))
        };
        raws.retain(|raw| !matches!(raw, Raw::Comment(new) if is_own(new)));
    }
    raws.sort_by_key(Raw::at);
    let mut look = Look {
        seen,
        ..Look::default()
    };
    if is_first {
        // It can also fail. Nobody waits for it.
        for raw in raws.iter().rev().take(3) {
            if let Ok(Ok(event)) = event(host, wanted, raw).await {
                look.sample = Some(event);
                break;
            }
        }
        return Ok(look);
    }
    let mut asked = 0;
    for raw in &raws {
        if let Some(refused) = stranger_at_once(host, wanted, raw) {
            look.refused.push(refused);
            continue;
        }
        if look.events.len() == MAX_EVENTS || asked == MAX_ASKED {
            let why = "Too much happened at once".to_owned();
            look.refused.push((None, why));
            continue;
        }
        asked += 1;
        match event(host, wanted, raw).await {
            Ok(Ok(event)) => look.events.push(event),
            Ok(Err(Some(refused))) => look.refused.push(refused),
            // It is closed or gone by now.
            Ok(Err(None)) | Err(Problem::NotFound) => {}
            // Somebody can write so much that it doesn't fit. The others still count.
            Err(Problem::Strange | Problem::NoRights) => {
                let about = match raw {
                    Raw::Item(item) => about(host, wanted, item.kind, item.number, None),
                    Raw::Comment(new) => about(host, wanted, new.kind, new.number, None),
                    Raw::Run(run) => of_run_title(wanted, run),
                };
                look.refused
                    .push((Some(about), "ADE could not read it".to_owned()));
            }
            Err(problem) => return Err(problem),
        }
    }
    Ok(look)
}

/// All that is newer than `seen`. At the first look, what is on the first page.
async fn read(
    host: &Host<'_>,
    wanted: &Wanted<'_>,
    seen: &Seen,
) -> Result<(Vec<Raw>, Seen), Problem> {
    let project = wanted.project;
    let is_github = host.target.kind == Kind::Github;
    let mut raws = Vec::new();
    let mut after = seen.clone();
    let has = |what| wanted.what.contains(&what);
    let lines = is_github && has(What::Comment);
    for (is_wanted, list, last) in [
        (
            has(What::Issue),
            List::Items(ItemKind::Issue),
            &mut after.issue,
        ),
        (
            has(What::Change),
            List::Items(ItemKind::Change),
            &mut after.change,
        ),
        (has(What::Comment), List::Comments, &mut after.comment),
        (lines, List::Lines, &mut after.line),
    ] {
        if is_wanted {
            raws.extend(newer(host, project, list, last).await?);
        }
    }
    // On GitHub, the list of issues has the pull requests, too.
    let counts = |raw: &Raw| match raw {
        Raw::Item(item) => {
            let of = match item.kind {
                ItemKind::Issue => What::Issue,
                ItemKind::Change => What::Change,
            };
            item.state == "open" && has(of)
        }
        _ => true,
    };
    raws.retain(counts);
    let mut known = BTreeSet::new();
    raws.retain(|raw| match raw {
        Raw::Item(item) => known.insert((item.kind == ItemKind::Issue, item.number)),
        _ => true,
    });
    if has(What::Check) {
        let (mut ids, mut fresh) = (BTreeSet::new(), Vec::new());
        for number in 0..MAX_PAGES {
            let (all, more) = entries(host, project, List::Runs, number, |_| true).await?;
            let count = all.len();
            let before = fresh.len();
            for raw in all {
                let Raw::Run(run) = raw else {
                    continue;
                };
                let known = seen
                    .checks
                    .as_ref()
                    .is_some_and(|all| all.contains(&run.id));
                // An old one comes back to the list when others are deleted.
                if ids.insert(run.id.clone()) && !known && run.at >= seen.from {
                    fresh.push(run);
                }
            }
            let all_new = count > 0 && fresh.len() - before == count;
            if !(more && all_new && seen.checks.is_some()) {
                break;
            }
        }
        if seen.checks.is_none() {
            after.from = fresh.iter().map(|run| run.at).max().unwrap_or_default();
        }
        after.checks = Some(ids);
        raws.extend(fresh.into_iter().map(Raw::Run));
    }
    Ok((raws, after))
}

/// A part of a page.
const FEW: usize = 5;

/// The lists, each with the newest first.
#[derive(Clone, Copy)]
enum List {
    Items(ItemKind),
    Comments,
    /// Of GitHub: comments on lines.
    Lines,
    /// Of checks that failed.
    Runs,
}

async fn page(
    host: &Host<'_>,
    project: &str,
    list: List,
    size: usize,
    at: u32,
) -> Result<(Vec<Raw>, bool), Problem> {
    let is_github = host.target.kind == Kind::Github;
    Ok(match list {
        List::Items(kind) => {
            let page = match is_github {
                true => github::newest(host, project, kind, size, at).await,
                false => gitlab::newest(host, project, kind, size, at).await,
            }?;
            let all = page.all.into_iter().map(Raw::Item);
            (all.collect(), page.next.is_some())
        }
        List::Comments | List::Lines => {
            let lines = matches!(list, List::Lines);
            let page = match is_github {
                true => github::new_comments(host, project, lines, size, at).await,
                false => gitlab::new_comments(host, project, size, at).await,
            }?;
            let all = page.all.into_iter().map(Raw::Comment);
            (all.collect(), page.next.is_some())
        }
        List::Runs => {
            let page = match is_github {
                true => github::failed_runs(host, project, size, at).await,
                false => gitlab::failed_runs(host, project, size, at).await,
            }?;
            let all = page.all.into_iter().map(Raw::Run);
            (all.collect(), page.next.is_some())
        }
    })
}

/// A page and whether there are more, for its number from 0. Somebody can write texts so long that
/// an answer with all entries is too large. Then smaller answers have them, the newest first, until
/// `goes_on` says that the rest doesn't matter.
async fn entries(
    host: &Host<'_>,
    project: &str,
    list: List,
    number: usize,
    goes_on: impl Fn(&[Raw]) -> bool,
) -> Result<(Vec<Raw>, bool), Problem> {
    let end = (number + 1) * PER_PAGE;
    let (mut from, mut size) = (number * PER_PAGE, PER_PAGE);
    let mut found = Vec::new();
    while from < end {
        let at = u32::try_from(from / size + 1).map_err(|_| Problem::NotFound)?;
        match page(host, project, list, size, at).await {
            Err(Problem::Strange) if size > 1 => size = if size > FEW { FEW } else { 1 },
            Err(problem) => return Err(problem),
            Ok((all, more)) => {
                let more = more && goes_on(&all);
                found.extend(all);
                if !more {
                    return Ok((found, false));
                }
                from += size;
                if size == 1 && from.is_multiple_of(FEW) {
                    size = FEW;
                }
            }
        }
    }
    Ok((found, true))
}

/// Reads a list until something that was there at the last look.
async fn newer(
    host: &Host<'_>,
    project: &str,
    list: List,
    last: &mut Option<u64>,
) -> Result<Vec<Raw>, Problem> {
    let before = *last;
    // By their numbers, because a list can move between two pages.
    let mut fresh = BTreeMap::new();
    let goes_on = |all: &[Raw]| match before {
        Some(before) => all.iter().all(|one| one.number() > before),
        // What is on a page can be something that doesn't count here.
        None => all.is_empty(),
    };
    for number in 0..MAX_PAGES {
        let (all, more) = entries(host, project, list, number, goes_on).await?;
        let all = all.into_iter().map(|one| (one.number(), one));
        fresh.extend(all.filter(|(number, _)| Some(*number) > before));
        if !more {
            break;
        }
    }
    let highest = fresh.keys().next_back().copied();
    *last = Some(highest.unwrap_or(before.unwrap_or_default()));
    Ok(fresh.into_values().collect())
}

/// What ADE refused, and why. Without it, there is nothing to say.
type Refused = Option<(Option<String>, String)>;

/// Why this person starts nothing.
fn stranger(wanted: &Wanted<'_>, person: &Person) -> Option<String> {
    if wanted.everyone {
        return None;
    }
    match person.trust {
        Trust::Inside => None,
        Trust::Outside => Some("It is from somebody outside the project".to_owned()),
        Trust::Unknown => Some("ADE can't tell whether it is from the project".to_owned()),
    }
}

/// In words of ADE, with the name of this person.
fn about(
    host: &Host<'_>,
    wanted: &Wanted<'_>,
    kind: ItemKind,
    number: u64,
    of: Option<(&Person, bool)>,
) -> String {
    let name = name_of(&code_ref(host, wanted, kind, number));
    match of {
        None => name,
        Some((person, true)) => {
            let login = one_line(&person.login);
            format!("Comment of {login} on {}", lower(&name))
        }
        Some((person, false)) => format!("{name}, by {}", one_line(&person.login)),
    }
}

fn code_ref(host: &Host<'_>, wanted: &Wanted<'_>, kind: ItemKind, number: u64) -> CodeRef {
    CodeRef {
        app: host.target.kind,
        address: host.target.address.clone(),
        project: wanted.project.to_owned(),
        kind,
        number,
    }
}

/// Anybody can write many of them. So nothing more is asked when the list says it already.
fn stranger_at_once(
    host: &Host<'_>,
    wanted: &Wanted<'_>,
    raw: &Raw,
) -> Option<(Option<String>, String)> {
    let (kind, number, person, is_comment) = match raw {
        Raw::Item(item) if item.author.trust == Trust::Outside => {
            (item.kind, item.number, &item.author, false)
        }
        Raw::Comment(new) => (new.kind, new.number, &new.comment.author, true),
        _ => return None,
    };
    let why = stranger(wanted, person)?;
    let about = about(host, wanted, kind, number, Some((person, is_comment)));
    Some((Some(about), why))
}

async fn event(
    host: &Host<'_>,
    wanted: &Wanted<'_>,
    raw: &Raw,
) -> Result<Result<Event, Refused>, Problem> {
    match raw {
        Raw::Item(item) => of_item(host, wanted, item.kind, item.number, None).await,
        Raw::Comment(new) => {
            of_item(
                host,
                wanted,
                new.kind,
                new.number,
                Some((new.id, &new.comment)),
            )
            .await
        }
        Raw::Run(run) => of_run(host, wanted, run).await,
    }
}

/// An issue, a request, or a comment on one.
async fn of_item(
    host: &Host<'_>,
    wanted: &Wanted<'_>,
    kind: ItemKind,
    number: u64,
    comment: Option<(u64, &Comment)>,
) -> Result<Result<Event, Refused>, Problem> {
    let item = code_ref(host, wanted, kind, number);
    let about = |person: &Person| {
        let of = (person, comment.is_some());
        Some(about(host, wanted, kind, number, Some(of)))
    };
    let place = Place {
        project: wanted.project,
        kind,
        number,
    };
    let detail = match host.target.kind {
        Kind::Github => github::detail(host, &place).await,
        Kind::Gitlab => gitlab::detail(host, &place).await,
    }?;
    let author = comment.map_or(&detail.item.author, |(_, comment)| &comment.author);
    if comment.is_none() {
        if detail.item.state != "open" {
            return Ok(Err(None));
        }
        if let Some(why) = stranger(wanted, author) {
            return Ok(Err(Some((about(author), why))));
        }
    }
    let mut parts = Parts::new(&detail, &item);
    let name = match comment {
        Some((id, comment)) => {
            parts.add(
                Some(&comment.id),
                &who(&comment.author),
                &with_place(comment),
            );
            let list = match (host.target.kind, comment.id.starts_with('c')) {
                (Kind::Github, true) => "line",
                _ => "comment",
            };
            format!("{list}:{id}")
        }
        None => {
            if !detail.text.trim().is_empty() {
                parts.add(None, "Its text", &detail.text);
            }
            match kind {
                ItemKind::Issue => format!("issue:{number}"),
                ItemKind::Change => format!("change:{number}"),
            }
        }
    };
    Ok(Ok(Event {
        name,
        about: about(author),
        values: values(wanted, &detail, &author.login),
        outside: parts.outside(Some(&item)),
    }))
}

fn lower(name: &str) -> String {
    let mut letters = name.chars();
    let first = letters.next().map(|first| first.to_ascii_lowercase());
    first.into_iter().chain(letters).collect()
}

/// The names are in the contract.
fn values(wanted: &Wanted<'_>, detail: &Detail, author: &str) -> BTreeMap<String, String> {
    let item = &detail.item;
    let mut all = vec![
        ("project", wanted.project.to_owned()),
        ("number", item.number.to_string()),
        ("author", author.to_owned()),
        ("url", item.url.clone()),
    ];
    if let Some(change) = &detail.change {
        all.push(("branch", change.from.clone()));
        all.push(("commit", change.commit.clone()));
    }
    named(all)
}

fn named(all: Vec<(&str, String)>) -> BTreeMap<String, String> {
    let all = all.into_iter().filter(|(_, value)| !value.is_empty());
    all.map(|(name, value)| (name.to_owned(), value)).collect()
}

/// What failed, and where.
fn of_run_title(wanted: &Wanted<'_>, run: &FailedRun) -> String {
    let on = match run.branch.is_empty() {
        true => String::new(),
        false => format!(" on {}", one_line(&run.branch)),
    };
    format!("A {} failed in {}{on}", run.what, wanted.project)
}

async fn of_run(
    host: &Host<'_>,
    wanted: &Wanted<'_>,
    run: &FailedRun,
) -> Result<Result<Event, Refused>, Problem> {
    let title = format!("A {} failed in {}", run.what, wanted.project);
    let about = Some(of_run_title(wanted, run));
    let is_fork = match host.target.kind {
        Kind::Github => run.fork,
        Kind::Gitlab => gitlab::is_of_fork(host, wanted.project, &run.branch).await?,
    };
    if !wanted.everyone {
        let why = match () {
            () if is_fork => "It is of code from another project",
            () if !run.by_member => "Somebody outside the project can have caused it",
            () => "",
        };
        if !why.is_empty() {
            return Ok(Err(Some((about, why.to_owned()))));
        }
    }
    let checks = match host.target.kind {
        Kind::Github => github::checks(host, wanted.project, &run.commit).await,
        Kind::Gitlab => {
            let id = run.id.parse().map_err(|_| Problem::Strange)?;
            gitlab::jobs_of(host, wanted.project, id).await
        }
    };
    let checks = match checks {
        Ok((checks, _)) => checks,
        // The account may see the run and not what is in it.
        Err(Problem::NoRights | Problem::NotFound) => Vec::new(),
        Err(problem) => return Err(problem),
    };
    let lines = [
        ("Name", run.name.as_deref().unwrap_or_default()),
        ("About", run.title.as_deref().unwrap_or_default()),
        ("Branch", &run.branch),
        ("Commit", &run.commit),
        ("Started by", &run.by),
        ("Page", run.url.as_deref().unwrap_or_default()),
    ];
    let lines = lines.iter().filter(|(_, value)| !value.is_empty());
    let lines: Vec<_> = lines
        .map(|(name, value)| format!("{name}: {}", one_line(value)))
        .collect();
    let mut parts = Parts::with(&title, lines.join("\n"));
    let failed: Vec<_> = checks.iter().filter(|one| one.state == "failed").collect();
    if !failed.is_empty() {
        let title = match is_fork {
            true => "Checks of this commit that failed, of code from another project",
            false => "Checks of this commit that failed",
        };
        parts.add(None, title, &check_lines(&failed));
    }
    let values = named(vec![
        ("project", wanted.project.to_owned()),
        ("branch", run.branch.clone()),
        ("commit", run.commit.clone()),
        ("author", run.by.clone()),
        ("url", run.url.clone().unwrap_or_default()),
        (
            "number",
            run.id.split('.').next().unwrap_or_default().to_owned(),
        ),
    ]);
    Ok(Ok(Event {
        name: format!("check:{}", run.id),
        about,
        values,
        outside: parts.outside(None),
    }))
}
