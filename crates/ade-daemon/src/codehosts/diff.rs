//! The lines of a diff that a comment of a review is about.

use std::collections::VecDeque;

use serde::Serialize;

/// So many lines lead up to the one with the comment.
const BEFORE: usize = 3;
/// And so many are there at most, when the comment is about more of them.
const MOST: usize = 12;
/// What is longer was made by a program.
const MAX_DIFF: usize = 1024 * 1024;
const MAX_LINE: usize = 500;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Line {
    pub kind: &'static str,
    /// Its numbers before and after the change.
    pub old: Option<u64>,
    pub new: Option<u64>,
    pub text: String,
}

/// A line, by its number before or after the change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum At {
    Old(u64),
    New(u64),
}

impl At {
    fn is(self, line: &Line) -> bool {
        match self {
            Self::Old(number) => line.old == Some(number),
            Self::New(number) => line.new == Some(number),
        }
    }
}

/// The lines that end with `last`, or with the end of the diff. Nothing when that line isn't there.
/// `first` is where the comment begins, when it is about several lines.
pub fn lines_of(diff: &str, first: Option<At>, last: Option<At>) -> Vec<Line> {
    let diff = &diff[..diff.floor_char_boundary(MAX_DIFF)];
    let mut kept: VecDeque<Line> = VecDeque::with_capacity(MOST + 1);
    let mut numbers = None;
    let mut found = last.is_none();
    for text in diff.lines() {
        if let Some(start) = header(text) {
            // The lines before it are from another place.
            kept.clear();
            numbers = start;
            continue;
        }
        let Some((old, new)) = &mut numbers else {
            continue;
        };
        let (kind, text) = match text.as_bytes().first() {
            Some(b'+') => ("added", &text[1..]),
            Some(b'-') => ("removed", &text[1..]),
            Some(b' ') => ("same", &text[1..]),
            None => ("same", text),
            // "\ No newline at end of file"
            Some(_) => continue,
        };
        let count = |is_there: bool, number: &mut u64| {
            is_there.then(|| {
                let this = *number;
                *number = number.saturating_add(1);
                this
            })
        };
        let line = Line {
            kind,
            old: count(kind != "added", old),
            new: count(kind != "removed", new),
            text: text[..text.floor_char_boundary(MAX_LINE)].to_owned(),
        };
        let is_last = last.is_some_and(|last| last.is(&line));
        kept.push_back(line);
        if kept.len() > MOST {
            kept.pop_front();
        }
        if is_last {
            found = true;
            break;
        }
    }
    if !found {
        return Vec::new();
    }
    let usual = kept.len().saturating_sub(BEFORE + 1);
    let begin = first.map_or(usual, |first| {
        let at = kept.iter().position(|line| first.is(line));
        // It begins before the lines that are kept, or it isn't there.
        at.unwrap_or(0).min(usual)
    });
    kept.drain(..begin);
    kept.into()
}

/// The first numbers of `@@ -12,5 +12,7 @@`. `None`: it is no such line. `Some(None)`: it can't be read.
fn header(text: &str) -> Option<Option<(u64, u64)>> {
    let (both, _) = text.strip_prefix("@@ -")?.split_once(" @@")?;
    let first = |part: &str| part.split(',').next()?.parse().ok();
    let numbers = both
        .split_once(" +")
        .and_then(|(old, new)| Some((first(old)?, first(new)?)));
    Some(numbers)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIFF: &str = "@@ -10,6 +10,7 @@ fn main() {\n one\n two\n-three\n+three!\n+four\n five\n six\n@@ -40,2 +41,2 @@\n forty\n-old\n+new\n\\ No newline at end of file\n";

    fn short(lines: &[Line]) -> Vec<String> {
        let number = |one: Option<u64>| one.map_or("-".to_owned(), |one| one.to_string());
        lines
            .iter()
            .map(|one| {
                format!(
                    "{} {} {} {}",
                    number(one.old),
                    number(one.new),
                    one.kind,
                    one.text
                )
            })
            .collect()
    }

    #[test]
    fn the_lines_should_end_with_the_one_of_the_comment() {
        assert_eq!(
            short(&lines_of(DIFF, None, Some(At::New(13)))),
            [
                "11 11 same two",
                "12 - removed three",
                "- 12 added three!",
                "- 13 added four"
            ]
        );
        assert_eq!(
            short(&lines_of(DIFF, None, Some(At::Old(12)))),
            ["10 10 same one", "11 11 same two", "12 - removed three"]
        );
        // The part before is from another place of the file.
        assert_eq!(
            short(&lines_of(DIFF, None, Some(At::New(42)))),
            ["40 41 same forty", "41 - removed old", "- 42 added new"]
        );
        assert_eq!(
            lines_of(DIFF, None, None),
            lines_of(DIFF, None, Some(At::New(42)))
        );
    }

    #[test]
    fn a_comment_about_several_lines_should_show_them() {
        let all = lines_of(DIFF, Some(At::New(10)), Some(At::New(15)));
        assert_eq!(all.len(), 7);
        assert_eq!(all[0].text, "one");
        let long: String = (1..=40).map(|n| format!("+line {n}\n")).collect();
        let all = lines_of(
            &format!("@@ -0,0 +1,40 @@\n{long}"),
            Some(At::New(2)),
            Some(At::New(30)),
        );
        assert_eq!((all.len(), all[0].new), (MOST, Some(19)));
    }

    #[test]
    fn what_is_no_diff_should_show_nothing() {
        for (diff, last) in [
            ("", None),
            ("text", None),
            ("@@ -a,1 +b,1 @@\n+one", None),
            (DIFF, Some(At::New(30))),
            ("@@ -1 +1 @@\n+one", Some(At::Old(1))),
        ] {
            assert_eq!(lines_of(diff, None, last), [], "{diff}");
        }
        let end = format!("@@ -1 +{} @@\n+one\n+two", u64::MAX);
        assert_eq!(lines_of(&end, None, None).len(), 2);
        let wide = format!("@@ -1 +1 @@\n+{}", "é".repeat(MAX_LINE));
        assert_eq!(lines_of(&wide, None, None)[0].text.len(), MAX_LINE);
    }
}
