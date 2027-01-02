//! Files that the user chose with `@` in the composer. The text holds `@src/a.ts`, or
//! `@"my notes.md"` when the path has a space. The app finds them in the same way, in
//! `packages/client/src/mentions.ts`.

use std::fmt::Write;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

use serde_json::{Value, json};

#[derive(Debug, PartialEq, Eq)]
pub enum Part<'a> {
    Text(&'a str),
    File(&'a str),
}

/// Cuts a message into text and the files in it. Files that the text does not have come at the
/// end. `names` are the models, agents and servers in it. They stay text, also when a file is
/// called the same.
pub fn parts<'a>(text: &'a str, files: &'a [String], names: &[&str]) -> Vec<Part<'a>> {
    let mut parts = Vec::new();
    let mut used = vec![false; files.len()];
    let mut start = 0;
    let mut before = None;
    let mut skip_to = 0;
    for (at, c) in text.char_indices() {
        let may_start = before.is_none_or(|c: char| c.is_whitespace() || c == '(');
        before = Some(c);
        if at < skip_to || c != '@' || !may_start {
            continue;
        }
        let Some((file, length)) = file_at(&text[at + 1..], files) else {
            continue;
        };
        let name = names.iter().filter(|name| stands(&text[at + 1..], name));
        if let Some(name) = name.map(|name| name.len()).max()
            && name >= length
        {
            skip_to = at + 1 + name;
            continue;
        }
        if start < at {
            parts.push(Part::Text(&text[start..at]));
        }
        parts.push(Part::File(&files[file]));
        used[file] = true;
        start = at + 1 + length;
        skip_to = start;
    }
    if start < text.len() {
        parts.push(Part::Text(&text[start..]));
    }
    let left = files.iter().zip(used).filter(|(_, used)| !used);
    parts.extend(left.map(|(path, _)| Part::File(path)));
    parts
}

/// The number of the longest path that stands here, and how much of the text it takes.
fn file_at(text: &str, files: &[String]) -> Option<(usize, usize)> {
    let quoted = text.strip_prefix('"');
    let fits = files.iter().enumerate().filter_map(|(number, path)| {
        let length = match quoted {
            Some(text) => {
                text.strip_prefix(path.as_str())?.strip_prefix('"')?;
                path.len() + 2
            }
            None => {
                if !stands(text, path) {
                    return None;
                }
                path.len()
            }
        };
        Some((number, length))
    });
    fits.max_by_key(|(_, length)| *length)
}

fn stands(text: &str, word: &str) -> bool {
    let after = text.strip_prefix(word);
    after.is_some_and(|after| !word.is_empty() && !goes_on(after))
}

/// The path does not end here, so this is another one.
fn goes_on(after: &str) -> bool {
    let word = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '/');
    let mut after = after.chars();
    match after.next() {
        Some('.') => after.next().is_some_and(word),
        Some(c) => word(c),
        None => false,
    }
}

/// The link that the agent gets, without the content.
pub fn link(folder: &Path, path: &str) -> Value {
    let name = path.rsplit('/').next().unwrap_or(path);
    json!({ "type": "resource_link", "uri": address(&folder.join(path)), "name": name })
}

fn address(path: &Path) -> String {
    let mut address = "file://".to_owned();
    for &byte in path.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte) {
            address.push(byte.into());
        } else {
            let _ = write!(address, "%{byte:02X}");
        }
    }
    address
}

#[cfg(test)]
mod tests {
    use super::Part::{File, Text};
    use super::*;

    #[test]
    fn files_should_stand_where_the_text_has_them() {
        let files = ["a.ts", "a.ts.md", "src/é a.ts", "b"].map(str::to_owned);
        let cases: &[(&str, &[Part])] = &[
            ("", &[]),
            ("See @a.ts.", &[Text("See "), File("a.ts"), Text(".")]),
            ("@a.ts.md", &[File("a.ts.md")]),
            ("@a.ts @b", &[File("a.ts"), Text(" "), File("b")]),
            (
                "(@\"src/é a.ts\")é",
                &[Text("("), File("src/é a.ts"), Text(")é")],
            ),
            // Not one of these files.
            ("me@a.ts", &[Text("me@a.ts")]),
            ("@a.tsx", &[Text("@a.tsx")]),
            ("@a.ts/b", &[Text("@a.ts/b")]),
            ("@a.ts.old", &[Text("@a.ts.old")]),
            ("@@b", &[Text("@@b")]),
        ];
        for (text, wanted) in cases {
            let found = parts(text, &files, &[]);
            let (inside, rest) = found.split_at(wanted.len());
            assert_eq!(&inside, wanted, "{text}");
            let missing = files.iter().filter(|f| !wanted.contains(&File(f)));
            let missing: Vec<_> = missing.map(|f| File(f)).collect();
            assert_eq!(rest, missing, "{text}");
        }
    }

    #[test]
    fn a_name_should_stay_text_also_when_a_file_is_called_the_same() {
        let files = ["Codex", "README.md"].map(str::to_owned);
        let names = ["Codex", "README.md Pro"];
        let text = "Ask @Codex for @\"Codex\", and @README.md Pro for @README.md";
        assert_eq!(
            parts(text, &files, &names),
            [
                Text("Ask @Codex for "),
                File("Codex"),
                Text(", and @README.md Pro for "),
                File("README.md"),
            ]
        );
    }

    #[test]
    fn a_link_should_keep_every_letter_of_the_path() {
        assert_eq!(
            link(Path::new("/p"), "a b/é#?%.ts"),
            json!({
                "type": "resource_link",
                "uri": "file:///p/a%20b/%C3%A9%23%3F%25.ts",
                "name": "é#?%.ts",
            })
        );
    }
}
