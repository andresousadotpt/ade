//! What both code hosts have in common, and how their answers are read.

use axum::http::HeaderMap;
use axum::http::header::LINK;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::diff::Line;
use super::send::Problem;

pub const PER_PAGE: usize = 50;
/// Of the lists that are asked for once, and of everything that is part of something else.
pub const MANY: usize = 100;
/// The longest text of a stranger, in bytes.
const MAX_TEXT: usize = 256 * 1024;
const MAX_LINE: usize = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemKind {
    Issue,
    /// A pull request or a merge request.
    Change,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mine {
    Review,
    Created,
    Assigned,
}

/// Whether a person belongs to the project. On GitHub, they may not always change it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Trust {
    Inside,
    Outside,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Person {
    pub login: String,
    pub trust: Trust,
}

#[derive(Debug, Serialize)]
pub struct Project {
    pub path: String,
    pub name: String,
    pub url: String,
    pub private: bool,
    pub archived: bool,
    pub branch: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub kind: ItemKind,
    pub project: String,
    pub number: u64,
    /// Of this one alone, also when another project gets the same name.
    #[serde(skip)]
    pub id: Option<u64>,
    pub url: String,
    pub title: String,
    pub state: &'static str,
    pub draft: bool,
    pub author: Person,
    /// 0: unknown.
    pub created_at: i64,
    pub updated_at: i64,
    pub labels: Vec<String>,
    pub comments: Option<u64>,
}

#[derive(Debug, Serialize)]
pub struct Detail {
    #[serde(flatten)]
    pub item: Item,
    pub text: String,
    pub change: Option<Change>,
}

#[derive(Debug, Serialize)]
pub struct Change {
    pub from: String,
    pub to: String,
    pub commit: String,
    pub fork: bool,
    pub added: Option<u64>,
    pub removed: Option<u64>,
    pub files: Option<u64>,
    pub merge: &'static str,
    pub reason: Option<String>,
    pub approvals: Approvals,
}

#[derive(Debug, Default, Serialize)]
pub struct Approvals {
    pub by: Vec<String>,
    /// None: nobody says how many it takes.
    pub wanted: Option<u64>,
    /// Who asked for changes.
    pub changes: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct Comment {
    pub id: String,
    pub author: Person,
    pub text: String,
    pub at: i64,
    pub path: Option<String>,
    pub line: Option<u64>,
    pub resolved: Option<bool>,
    pub thread: String,
    /// The lines that it is about, as they were when it was written.
    pub code: Vec<Line>,
}

#[derive(Debug, Serialize)]
pub struct Check {
    pub id: String,
    pub name: String,
    pub state: &'static str,
    pub url: Option<String>,
    pub group: Option<String>,
    /// How long it took, in milliseconds. None: it isn't over, or nobody says it.
    pub took: Option<i64>,
    /// What went wrong, in the words of the check.
    pub says: Option<String>,
    /// The file that this is about.
    pub file: Option<String>,
}

/// A comment from the list of a whole project.
pub struct New {
    /// Later ones have a higher one.
    pub id: u64,
    pub comment: Comment,
    pub kind: ItemKind,
    pub number: u64,
}

/// A run of checks that failed, on any branch.
pub struct FailedRun {
    /// Another one when it runs again.
    pub id: String,
    /// What the code host calls such a run.
    pub what: &'static str,
    pub name: Option<String>,
    pub title: Option<String>,
    pub branch: String,
    pub commit: String,
    pub url: Option<String>,
    pub by: String,
    /// Of code from another project.
    pub fork: bool,
    /// Nobody from outside can have started it.
    pub by_member: bool,
    pub at: i64,
}

/// What a pull request or merge request is made of.
#[derive(Deserialize)]
pub struct NewChange {
    pub project: String,
    /// The branch with the work, and the one that it goes into.
    pub from: String,
    pub to: String,
    pub title: String,
    pub text: String,
    #[serde(default)]
    pub draft: bool,
}

pub struct Page<T> {
    pub all: Vec<T>,
    /// What to ask for to get more.
    pub next: Option<String>,
    /// Something of this page is missing.
    pub cut: bool,
}

/// One item of a project.
pub struct Place<'a> {
    pub project: &'a str,
    pub kind: ItemKind,
    pub number: u64,
}

// ---- Reading ----

/// Something that must be there.
pub fn need<T>(value: Option<T>) -> Result<T, Problem> {
    value.ok_or(Problem::Strange)
}

/// Not more than were asked for, whatever came.
pub fn list(value: &Value, most: usize) -> Result<&[Value], Problem> {
    let all = need(value.as_array())?;
    Ok(&all[..all.len().min(most)])
}

/// The texts of a list that doesn't have to be there.
pub fn lines<'a>(all: impl Iterator<Item = &'a Value>, most: usize) -> Vec<String> {
    all.filter_map(line).take(most).collect()
}

/// A text on one line.
pub fn line(value: &Value) -> Option<String> {
    Some(cut(value.as_str()?, MAX_LINE))
}

/// A text of a person. None and null are an empty one.
pub fn text(value: &Value) -> String {
    cut(value.as_str().unwrap_or_default(), MAX_TEXT)
}

fn cut(text: &str, most: usize) -> String {
    text[..text.floor_char_boundary(most)].to_owned()
}

pub fn flag(value: &Value) -> bool {
    value.as_bool().unwrap_or_default()
}

/// A link to anywhere.
pub fn link(value: &Value) -> Option<String> {
    let text = value.as_str()?;
    let is_plain = text.len() <= 2048 && text.bytes().all(|byte| byte.is_ascii_graphic());
    (is_plain && text.starts_with("https://")).then(|| text.to_owned())
}

/// The path of a project: `owner/name`, or longer at GitLab.
pub fn check_project(path: &str) -> bool {
    let fits = |part: &str| {
        let letters = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
        !part.is_empty() && part != "." && part != ".." && part.chars().all(letters)
    };
    path.len() <= 512 && path.contains('/') && path.split('/').all(fits)
}

pub fn check_commit(commit: &str) -> bool {
    matches!(commit.len(), 40 | 64) && commit.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// The path of a project in an answer. It becomes a part of addresses.
pub fn project_path(path: Option<&str>) -> Result<String, Problem> {
    need(path.filter(|path| check_project(path)).map(str::to_owned))
}

/// The number of a page.
pub fn page(text: &str) -> Result<u32, Problem> {
    let number = text.parse().ok().filter(|page| (1..=10_000).contains(page));
    number.ok_or(Problem::NotFound)
}

/// The next page, when the code host says that there is one. Its own address for it is not used.
pub fn next(headers: &HeaderMap, page: u32) -> Option<String> {
    let links = headers
        .get_all(LINK)
        .iter()
        .filter_map(|link| link.to_str().ok());
    let mut parts = links.flat_map(|link| link.split(','));
    let more = parts.any(|part| part.split(';').any(|part| part.trim() == "rel=\"next\""));
    more.then(|| (page + 1).to_string())
}

/// The milliseconds since 1970 of `2026-12-31T10:11:12Z`, `2026-12-31T10:11:12.5+02:00`,
/// `2026-12-31 10:11:12 UTC` and `2026-12-31`.
pub fn time(text: &str) -> Option<i64> {
    let number = |from: usize, to: usize| -> Option<i64> {
        let part = text.get(from..to)?;
        let is_number = part.bytes().all(|byte| byte.is_ascii_digit());
        is_number.then(|| part.parse().ok())?
    };
    let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    if text.get(4..5)? != "-" || text.get(7..8)? != "-" {
        return None;
    }
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    // Counts the days with a year that begins in March, so that the 29th of February is its last.
    let (year, month) = if month > 2 {
        (year, month - 3)
    } else {
        (year - 1, month + 9)
    };
    let in_year = (153 * month + 2) / 5 + day - 1;
    let days = year * 365 + year / 4 - year / 100 + year / 400 + in_year - 719_468;
    let mut seconds = days * 86_400;
    if text.len() > 10 {
        let (hour, minute, second) = (number(11, 13)?, number(14, 16)?, number(17, 19)?);
        if hour > 23 || minute > 59 || second > 60 {
            return None;
        }
        seconds += hour * 3600 + minute * 60 + second;
        let rest = text
            .get(19..)?
            .trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
        seconds -= offset(rest.trim())?;
    }
    Some(seconds * 1000)
}

/// The seconds before or after UTC.
fn offset(text: &str) -> Option<i64> {
    if matches!(text, "" | "Z" | "UTC") {
        return Some(0);
    }
    let sign = match text.as_bytes()[0] {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let digits: String = text[1..].chars().filter(|c| *c != ':').collect();
    if digits.len() != 4 || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let number: i64 = digits.parse().ok()?;
    Some(sign * (number / 100 * 3600 + number % 100 * 60))
}

pub fn when(value: &Value) -> i64 {
    value.as_str().and_then(time).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;

    use super::*;

    #[test]
    fn a_time_should_be_read_in_every_form() {
        for (text, seconds) in [
            ("1970-01-01", 0),
            ("2000-02-29", 951_782_400),
            ("2000-03-01", 951_868_800),
            ("2027-03-31 12:00:00 UTC", 1_806_494_400),
            ("2027-03-31 12:00:00 +0200", 1_806_487_200),
            ("2027-03-31T12:00:00Z", 1_806_494_400),
            ("2027-03-31T12:00:00.123Z", 1_806_494_400),
            ("2027-03-31T12:00:00.123-05:30", 1_806_514_200),
        ] {
            assert_eq!(time(text), Some(seconds * 1000), "{text}");
        }
        for text in [
            "",
            "never",
            "2027-13-01",
            "2027-00-01",
            "2027-01-32",
            "2027/01/01",
            "2027-01-01T25:00:00Z",
            "2027-01-01T10",
            "2027-01-01T10:00:00 CET",
            "2027-01-01T10:00:00+é",
            "+027-01-01",
        ] {
            assert_eq!(time(text), None, "{text}");
        }
    }

    #[test]
    fn the_next_page_should_come_from_the_header_without_its_address() {
        let headers =
            |link: &'static str| HeaderMap::from_iter([(LINK, HeaderValue::from_static(link))]);
        let both =
            "<https://evil.example/?page=9>; rel=\"next\", <https://a/?page=3>; rel=\"last\"";
        assert_eq!(next(&headers(both), 1).as_deref(), Some("2"));
        assert_eq!(next(&headers("<https://a/?page=1>; rel=\"prev\""), 2), None);
        assert_eq!(next(&HeaderMap::new(), 1), None);
    }

    #[test]
    fn the_path_of_a_project_should_lead_nowhere_else() {
        for path in ["acme/api", "acme/shop/web.site", "a-b/c_d"] {
            assert!(check_project(path), "{path}");
        }
        for path in [
            "",
            "acme",
            "/acme",
            "acme/",
            "acme//api",
            "acme/..",
            "./api",
            "acme/a b",
            "acme/api?x",
            "acme/%2e",
            "acme/äpi",
        ] {
            assert!(!check_project(path), "{path}");
        }
    }

    #[test]
    fn a_link_should_be_safe_to_show() {
        let check = |text: &str| link(&text.into()).is_some();
        assert!(check("https://ci.example/run/1"));
        for text in [
            "http://ci.example",
            "javascript:alert(1)",
            "https://a\u{202e}b",
            "https://a b",
            "",
        ] {
            assert!(!check(text), "{text}");
        }
    }
}
