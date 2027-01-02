//! Finds text in a session, also in rows that the app has not loaded. `docs/find.md` is the contract.
//!
//! Reads everything each time, from the end to the start. That is fast enough, needs no index that
//! could be wrong, and costs nothing while nobody searches.

use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use memchr::memmem::Finder;
use rusqlite::{Connection, params};
use serde::Serialize;
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

use crate::model::{Content, RowBody, Value};
use crate::store::{self, Store};

pub const MAX_QUESTION: usize = 200;
const MAX_ROWS: usize = 1_000;
/// For the whole search.
const TIME: Duration = Duration::from_secs(3);
/// For one visit to the database. Between two of them, a search that nobody waits for can end.
const VISIT: Duration = Duration::from_millis(100);

#[derive(Debug, PartialEq, Serialize)]
pub struct Find {
    row: i64,
    /// How often it is in what the row shows.
    count: usize,
    /// It is in the output.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    output: bool,
}

#[derive(Debug, Serialize)]
pub struct Finds {
    finds: Vec<Find>,
    more: bool,
}

pub async fn search(store: &Arc<Store>, num: i64, question: &str) -> Result<Finds> {
    let question = Arc::new(Question::new(question));
    let end = Instant::now() + TIME;
    let mut finds = Vec::new();
    let mut before = (!question.empty).then_some(i64::MAX);
    while let Some(row) = before {
        if finds.len() >= MAX_ROWS || Instant::now() >= end {
            break;
        }
        let question = Arc::clone(&question);
        let room = MAX_ROWS - finds.len();
        let (new, next) = store
            .read(move |conn| visit(conn, num, &question, row, room))
            .await?;
        finds.extend(new);
        before = next;
    }
    finds.reverse();
    Ok(Finds {
        finds,
        more: before.is_some(),
    })
}

/// Looks at the rows before `before`, the last one first. Also gives where to go on, if there is
/// more.
fn visit(
    conn: &Connection,
    num: i64,
    question: &Question,
    before: i64,
    room: usize,
) -> Result<(Vec<Find>, Option<i64>)> {
    let start = Instant::now();
    let mut statement = conn.prepare_cached(
        "SELECT idx, id, first_seq, last_seq, body, text FROM rows
         LEFT JOIN outputs ON outputs.session = rows.session AND row_id = id
         WHERE rows.session = ?1 AND idx < ?2 ORDER BY idx DESC",
    )?;
    let mut rows = statement.query(params![num, before])?;
    let mut finds = Vec::new();
    let mut folded = Vec::new();
    while let Some(row) = rows.next()? {
        let index = row.get(0)?;
        let mut body: RowBody = serde_json::from_str(row.get_ref(4)?.as_str()?)?;
        if let RowBody::Text { text, done: false } = &mut body {
            let id: String = row.get(1)?;
            *text = store::join_text(conn, num, &id, row.get(2)?, row.get(3)?)?;
        }
        let count = shown(&body)
            .into_iter()
            .map(|text| question.count(text, &mut folded))
            .sum();
        let output = row.get_ref(5)?.as_str_or_null()?;
        let output = output.filter(|_| !matches!(body, RowBody::Tool { thought: true, .. }));
        let output = output.is_some_and(|text| question.is_in(text, &mut folded));
        if count > 0 || output {
            finds.push(Find {
                row: index,
                count,
                output,
            });
        }
        if finds.len() >= room || start.elapsed() >= VISIT {
            return Ok((finds, (index > 0).then_some(index)));
        }
    }
    Ok((finds, None))
}

/// The texts of a row that the chat shows, apart from its output.
fn shown(body: &RowBody) -> Vec<&str> {
    match body {
        RowBody::User {
            text,
            comments,
            outside,
            ..
        } => {
            let comments = comments.iter().map(|comment| &*comment.text);
            let parts = outside.iter().flat_map(|outside| &outside.parts);
            let parts = parts.flat_map(|part| [&*part.title, &*part.text]);
            comments.chain([&**text]).chain(parts).collect()
        }
        RowBody::Text { text, .. } | RowBody::Notice { text, .. } => {
            vec![text]
        }
        RowBody::Images { .. } => Vec::new(),
        RowBody::Plan { entries } => entries.iter().map(|entry| &*entry.text).collect(),
        // The chat says it in words of its own.
        RowBody::Tool {
            compaction: Some(_),
            ..
        }
        | RowBody::Tool { thought: true, .. } => Vec::new(),
        RowBody::Tool { target, .. } => vec![target],
        RowBody::Ask { title, detail, .. } => vec![title, detail],
        RowBody::Question {
            message,
            fields,
            content,
            ..
        } => {
            let titles = fields.iter().map(|field| &*field.title);
            let answers = content.iter().flat_map(Content::values).flat_map(answer);
            [&**message]
                .into_iter()
                .chain(titles)
                .chain(answers)
                .collect()
        }
        RowBody::Secret { name, .. } => vec![name],
        RowBody::Proposal { title, text, .. } => vec![title, text],
        RowBody::Command { command, names, .. } => [command]
            .into_iter()
            .chain(names)
            .map(String::as_str)
            .collect(),
    }
}

fn answer(answer: &Value) -> Vec<&str> {
    match answer {
        Value::Text(text) => vec![text],
        Value::Texts(list) => list.iter().map(String::as_str).collect(),
        _ => Vec::new(),
    }
}

struct Question {
    /// Folded.
    words: Finder<'static>,
    empty: bool,
    /// It has signs of Markdown in it.
    signs: bool,
}

impl Question {
    fn new(text: &str) -> Self {
        let signs = text.contains(['*', '`']);
        let mut words = Vec::new();
        fold(text.trim(), signs, &mut words);
        Self {
            empty: words.is_empty(),
            words: Finder::new(&words).into_owned(),
            signs,
        }
    }

    fn count(&self, text: &str, folded: &mut Vec<u8>) -> usize {
        fold(text, self.signs, folded);
        self.words.find_iter(folded).count()
    }

    fn is_in(&self, text: &str, folded: &mut Vec<u8>) -> bool {
        fold(text, self.signs, folded);
        self.words.find(folded).is_some()
    }
}

/// What becomes of an ASCII character. Nothing is for those that need a closer look.
const FOLDED: [u8; 256] = {
    let mut folded = [0; 256];
    let mut byte = b' ';
    while byte <= b'~' {
        folded[byte as usize] = byte.to_ascii_lowercase();
        byte += 1;
    }
    folded[b'*' as usize] = 0;
    folded[b'`' as usize] = 0;
    folded[b'\n' as usize] = b' ';
    folded[b'\t' as usize] = b' ';
    folded
};

/// Writes the text without what makes no difference. `packages/ui/src/fold-text.ts` does the same
/// for the marks. The chat shows Markdown without its `signs`.
fn fold(text: &str, signs: bool, out: &mut Vec<u8>) {
    out.clear();
    out.reserve(text.len());
    let bytes = text.as_bytes();
    let mut at = 0;
    while let Some(byte) = bytes.get(at) {
        let folded = FOLDED[usize::from(*byte)];
        if folded != 0 {
            at += 1;
            if folded != b' ' || out.last() != Some(&b' ') {
                out.push(folded);
            }
            continue;
        }
        let rest = &text[at..];
        let Some(c) = rest.chars().next() else { break };
        at += c.len_utf8();
        if c.is_whitespace() {
            if out.last() != Some(&b' ') {
                out.push(b' ');
            }
        } else if c == '\x1b' && rest[1..].starts_with('[') {
            // A colour. It ends with the first letter.
            let end = rest[2..].find(|c| matches!(c, '@'..='~'));
            at += end.map_or(rest.len(), |end| end + 2);
        } else if !matches!(c, '*' | '`') || signs {
            let letters = c.nfd().filter(|c| !is_combining_mark(*c));
            for letter in letters.flat_map(char::to_lowercase) {
                out.extend_from_slice(letter.encode_utf8(&mut [0; 4]).as_bytes());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count(question: &str, text: &str) -> usize {
        Question::new(question).count(text, &mut Vec::new())
    }

    #[test]
    fn what_makes_no_difference_should_be_found() {
        for (question, text) in [
            ("sessão", "A SESSAO"),
            ("SESSAO", "a sessa\u{303}o"),
            ("two words", "two\n\n  words"),
            ("the orders table", "the `orders` **table**"),
            ("**table", "the **table"),
            ("green text", "\x1b[32mgreen\x1b[0m text"),
            ("straße", "STRAßE"),
            ("日本", "こんにちは日本"),
            (" padded ", "padded"),
        ] {
            assert_eq!(count(question, text), 1, "{question}");
        }
        for (question, text) in [
            ("table", "tabel"),
            ("**table", "the table"),
            ("twowords", "two words"),
        ] {
            assert_eq!(count(question, text), 0, "{question}");
        }
        assert_eq!(count("aa", "aaaaa"), 2);
        assert_eq!(count("x", "\x1b["), 0);
    }
}
