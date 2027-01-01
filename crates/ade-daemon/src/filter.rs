//! Removes secrets from the output of a command, before anyone stores it, sends it or reads it.
//!
//! For each secret, this makes a list of the forms in which programs print a value: as it is, as
//! Base64, in an address, as hexadecimal digits and in JSON. Every place in the output is compared
//! with every form. Places that overlap are removed together, so that nothing is left over when one
//! secret is a part of another one.
//!
//! Output comes in pieces of any size. A place is decided only when enough of what follows it is
//! there, so the size of the pieces never changes the result.
//!
//! This prevents accidents. A program that wants to show a secret can always change it into a form
//! that is not in the list.

use std::ops::Range;

use base64::Engine;
use base64::prelude::{BASE64_STANDARD_NO_PAD, BASE64_URL_SAFE_NO_PAD};
use zeroize::{Zeroize, Zeroizing};

use crate::secret::Secret;

/// Shorter values and lines stay, because removing them would damage normal text.
const MIN_LENGTH: usize = 8;
/// Forms are found by this much of their start. No form is shorter than that.
const START: usize = MIN_LENGTH;
/// How much output is collected between two searches.
const PIECE: usize = 64 * 1024;

struct Form {
    /// Which secret it belongs to.
    secret: usize,
    text: Zeroizing<Vec<u8>>,
    encoding: Encoding,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Encoding {
    Plain,
    /// Programs break long lines of this, so one line break in the middle does not count.
    Hex,
    /// The same.
    Base64 {
        /// The next character still holds bits of the secret.
        open: bool,
    },
}

/// Takes output in pieces, and gives it back without the secrets.
pub struct Filter {
    names: Vec<String>,
    /// Sorted by their text.
    forms: Vec<Form>,
    /// Whether a form starts with this byte.
    starts: [bool; 256],
    /// Output that is not decided yet.
    held: Zeroizing<Vec<u8>>,
    /// How much must follow a place before it can be decided.
    ahead: usize,
    /// How much at the start of `held` belongs to a place that was already removed.
    covered: usize,
    hidden: usize,
}

impl Filter {
    pub fn new<'a>(secrets: impl IntoIterator<Item = (&'a str, &'a Secret)>) -> Self {
        let mut names = Vec::new();
        let mut forms: Vec<Form> = Vec::new();
        for (secret, (name, value)) in secrets.into_iter().enumerate() {
            names.push(name.to_owned());
            for value in parts(value.reveal()) {
                add_forms(&mut forms, secret, value);
            }
        }
        forms.retain(|form| form.text.len() >= START);
        forms.sort_by(|a, b| (&*a.text, a.encoding).cmp(&(&*b.text, b.encoding)));
        forms.dedup_by(|a, b| a.text == b.text && a.encoding == b.encoding);
        let mut starts = [false; 256];
        for form in &forms {
            starts[usize::from(form.text[0])] = true;
        }
        let ahead = forms.iter().map(Form::longest).max().unwrap_or(0);
        Self {
            names,
            forms,
            starts,
            // Never grows, because growing would leave a copy behind.
            held: Zeroizing::new(Vec::with_capacity(ahead + PIECE)),
            ahead,
            covered: 0,
            hidden: 0,
        }
    }

    /// How many places were removed so far.
    pub fn hidden(&self) -> usize {
        self.hidden
    }

    /// Takes the next piece. What is decided goes to `out`.
    pub fn push(&mut self, mut piece: &[u8], out: &mut Vec<u8>) {
        if self.forms.is_empty() {
            out.extend_from_slice(piece);
            return;
        }
        while !piece.is_empty() {
            let room = self.ahead + PIECE - self.held.len();
            let (now, later) = piece.split_at(room.min(piece.len()));
            self.held.extend_from_slice(now);
            piece = later;
            if self.held.len() == self.ahead + PIECE {
                self.decide(PIECE, out);
            }
        }
    }

    /// Gives the rest.
    pub fn finish(&mut self, out: &mut Vec<u8>) {
        self.decide(self.held.len(), out);
    }

    /// All of a text at once.
    pub fn clean(&mut self, text: &str) -> String {
        let mut out = Vec::new();
        self.push(text.as_bytes(), &mut out);
        self.finish(&mut out);
        String::from_utf8_lossy(&out).into_owned()
    }

    /// Decides the first `count` places of `held`, and forgets them.
    fn decide(&mut self, count: usize, out: &mut Vec<u8>) {
        let mut covered = self.covered;
        for at in 0..count {
            if let Some((end, secret)) = self.longest_at(at)
                && end > covered
            {
                out.extend_from_slice(format!("[{} hidden]", self.names[secret]).as_bytes());
                self.hidden += 1;
                covered = end;
            }
            if at >= covered {
                out.push(self.held[at]);
            }
        }
        self.covered = covered.saturating_sub(count);
        let left = self.held.len() - count;
        self.held.copy_within(count.., 0);
        self.held[left..].zeroize();
        self.held.truncate(left);
    }

    /// The end of the longest form that starts here, and its secret.
    fn longest_at(&self, at: usize) -> Option<(usize, usize)> {
        let held = &self.held[..];
        if !self.starts[usize::from(held[at])] {
            return None;
        }
        // The next characters as they are, and without a line break between them.
        let (mut plain, mut joined) = (Zeroizing::new([0; START]), Zeroizing::new([0; START]));
        let straight = held.get(at..at + START);
        if let Some(straight) = straight {
            plain.copy_from_slice(straight);
        }
        let mut place = at;
        let mut whole = true;
        for (index, byte) in joined.iter_mut().enumerate() {
            if index > 0 {
                place = after_break(held, place);
            }
            match held.get(place) {
                Some(&found) => *byte = found,
                None => whole = false,
            }
            place += 1;
        }
        let plain = straight.map(|_| (&plain[..], false));
        let joined = (whole && plain.is_none_or(|(plain, _)| *plain != joined[..]))
            .then_some((&joined[..], true));
        let found = [plain, joined].into_iter().flatten();
        found
            .flat_map(|(start, only_broken)| {
                let forms = &self.forms[self.starting_with(start)];
                forms
                    .iter()
                    .filter(move |form| !only_broken || form.encoding != Encoding::Plain)
            })
            .filter_map(|form| Some((form.end_at(held, at)?, form.secret)))
            .max_by_key(|(end, secret)| (*end, std::cmp::Reverse(*secret)))
    }

    fn starting_with(&self, start: &[u8]) -> Range<usize> {
        let from = self
            .forms
            .partition_point(|form| &form.text[..START] < start);
        let to = self
            .forms
            .partition_point(|form| &form.text[..START] <= start);
        from..to
    }
}

impl Form {
    /// Where this form ends, if it starts at `at`.
    fn end_at(&self, held: &[u8], at: usize) -> Option<usize> {
        if self.encoding == Encoding::Plain {
            let end = at + self.text.len();
            return (held.get(at..end)? == &self.text[..]).then_some(end);
        }
        let mut place = at;
        for (index, byte) in self.text.iter().enumerate() {
            if index > 0 {
                place = after_break(held, place);
            }
            if held.get(place) != Some(byte) {
                return None;
            }
            place += 1;
        }
        if self.encoding == (Encoding::Base64 { open: true }) {
            let is_digit = |byte: &u8| byte.is_ascii_alphanumeric() || b"+/-_".contains(byte);
            if held.get(place).is_some_and(is_digit) {
                place += 1;
            }
            let end = held.len().min(place + 2);
            place += held[place..end]
                .iter()
                .take_while(|&&byte| byte == b'=')
                .count();
        }
        Some(place)
    }

    /// The most that this form can take in the output.
    fn longest(&self) -> usize {
        match self.encoding {
            Encoding::Plain => self.text.len(),
            // Two characters for a line break after each one, and the end.
            Encoding::Hex | Encoding::Base64 { .. } => self.text.len() * 3 + 3,
        }
    }
}

/// Skips one line break.
fn after_break(held: &[u8], place: usize) -> usize {
    match held.get(place..) {
        Some([b'\r', b'\n', ..]) => place + 2,
        Some([b'\n', ..]) => place + 1,
        _ => place,
    }
}

/// The value, and each of its lines, when they are long enough.
fn parts(value: &str) -> Vec<&str> {
    let lines = value.lines().flat_map(|line| [line, line.trim()]);
    let mut parts: Vec<_> = std::iter::once(value)
        .chain([value.trim()])
        .chain(lines)
        .filter(|part| part.chars().count() >= MIN_LENGTH)
        .collect();
    parts.sort_unstable();
    parts.dedup();
    parts
}

fn add_forms(forms: &mut Vec<Form>, secret: usize, value: &str) {
    let mut add = |encoding, text: Vec<u8>| {
        forms.push(Form {
            secret,
            text: Zeroizing::new(text),
            encoding,
        });
    };
    add(Encoding::Plain, value.as_bytes().to_vec());

    // In Base64, the same text looks different at each of three positions. Only the characters that
    // hold nothing but bits of the secret are in the form.
    for engine in [BASE64_STANDARD_NO_PAD, BASE64_URL_SAFE_NO_PAD] {
        for before in 0..3 {
            let padded = Zeroizing::new([&[0; 2][..before], value.as_bytes()].concat());
            let text = Zeroizing::new(engine.encode(&*padded));
            let first = (before * 8).div_ceil(6);
            let last = padded.len() * 8 / 6;
            let open = last < text.len();
            add(
                Encoding::Base64 { open },
                text.as_bytes()[first..last].to_vec(),
            );
        }
    }

    for digits in [b"0123456789abcdef", b"0123456789ABCDEF"] {
        add(
            Encoding::Hex,
            value.bytes().flat_map(|byte| pair(digits, byte)).collect(),
        );
        // Programs do not agree on the characters that an address may have as they are.
        for kept in [
            "-_.~",
            "-_.!~*'()",
            "*-._ ",
            "-_.!~*'();/?:@&=+$,#",
            "-_.~/",
        ] {
            let mut text = Vec::with_capacity(value.len() * 3);
            for byte in value.bytes() {
                if byte == b' ' && kept.contains(' ') {
                    text.push(b'+');
                } else if byte.is_ascii_alphanumeric() || kept.as_bytes().contains(&byte) {
                    text.push(byte);
                } else {
                    text.push(b'%');
                    text.extend(pair(digits, byte));
                }
            }
            add(Encoding::Plain, text);
        }
        for (only_ascii, escaped) in [
            (false, ""),
            (true, ""),
            (false, "/"),
            (true, "/"),
            (false, "<>&"),
            (true, "<>&"),
        ] {
            add(Encoding::Plain, json(value, digits, only_ascii, escaped));
        }
    }
}

fn pair(digits: &[u8; 16], byte: u8) -> [u8; 2] {
    [byte >> 4, byte & 15].map(|digit| digits[usize::from(digit)])
}

/// The inside of a JSON text. `/` in `escaped` gets a backslash, and the others their number.
fn json(value: &str, digits: &[u8; 16], only_ascii: bool, escaped: &str) -> Vec<u8> {
    let mut text = Vec::with_capacity(value.len() * 6);
    for c in value.chars() {
        let short = match c {
            '"' | '\\' => Some(c),
            '/' if escaped.contains('/') => Some(c),
            '\n' => Some('n'),
            '\r' => Some('r'),
            '\t' => Some('t'),
            '\u{8}' => Some('b'),
            '\u{c}' => Some('f'),
            _ => None,
        };
        if let Some(short) = short {
            text.extend([b'\\', short as u8]);
        } else if c.is_control() && c.is_ascii() && c != '\u{7f}'
            || escaped.contains(c)
            || only_ascii && !c.is_ascii()
        {
            for unit in c.encode_utf16(&mut [0; 2]) {
                text.extend(b"\\u");
                text.extend(
                    unit.to_be_bytes()
                        .iter()
                        .flat_map(|&byte| pair(digits, byte)),
                );
            }
        } else {
            text.extend(c.encode_utf8(&mut [0; 4]).bytes());
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use base64::prelude::{BASE64_STANDARD, BASE64_URL_SAFE};

    use super::*;

    const URL: &str = "postgres://ana:p&ss \"wörd\"@db.example/acme?x=1+2";

    fn secrets(list: &[(&str, &str)]) -> Vec<(String, Secret)> {
        let secret =
            |(name, value): &(&str, &str)| ((*name).to_owned(), Secret::new((*value).to_owned()));
        list.iter().map(secret).collect()
    }

    fn filter(list: &[(String, Secret)]) -> Filter {
        Filter::new(list.iter().map(|(name, value)| (name.as_str(), value)))
    }

    /// Cleans the output as one piece, and then split in two at every position.
    fn clean(list: &[(&str, &str)], output: &[u8]) -> (String, usize) {
        let list = secrets(list);
        let run = |pieces: &[&[u8]]| {
            let mut filter = filter(&list);
            let mut out = Vec::new();
            for piece in pieces {
                filter.push(piece, &mut out);
            }
            filter.finish(&mut out);
            (String::from_utf8_lossy(&out).into_owned(), filter.hidden())
        };
        let whole = run(&[output]);
        for at in 0..=output.len() {
            let (first, second) = output.split_at(at);
            assert_eq!(run(&[first, second]), whole, "split at {at}");
        }
        let single: Vec<_> = output.chunks(1).collect();
        assert_eq!(run(&single), whole);
        whole
    }

    fn hex(value: &str) -> String {
        value.bytes().map(|byte| format!("{byte:02x}")).collect()
    }

    fn percent(value: &str, kept: &str) -> String {
        let one = |byte: u8| match char::from(byte) {
            c if c.is_ascii_alphanumeric() || kept.contains(c) => c.to_string(),
            _ => format!("%{byte:02X}"),
        };
        value.bytes().map(one).collect()
    }

    #[test]
    fn every_form_should_be_found_at_every_split() {
        let json = serde_json::to_string(URL).unwrap();
        let json = json.trim_matches('"').to_owned();
        let ascii = json.replace('ö', "\\u00f6");
        for form in [
            URL.to_owned(),
            hex(URL),
            hex(URL).to_uppercase(),
            percent(URL, "-_.~"),
            percent(URL, "-_.~").to_lowercase(),
            percent(URL, "-_.!~*'()"),
            percent(URL, "-_.!~*'();/?:@&=+$,#"),
            percent(URL, "*-._ ").replace(' ', "+"),
            json.clone(),
            ascii.clone(),
            json.replace('/', "\\/"),
            ascii.replace('/', "\\/"),
            json.replace('&', "\\u0026"),
        ] {
            let output = format!("before {form} after\n");
            let expected = ("before [DATABASE_URL hidden] after\n".to_owned(), 1);
            assert_eq!(clean(&[("DATABASE_URL", URL)], output.as_bytes()), expected);
        }
    }

    #[test]
    fn base64_should_be_found_at_all_positions_in_both_alphabets() {
        // Gives `+` and `/`, or `-` and `_`.
        let value = "~~~???>>>\u{ff}\u{ff}-token";
        for before in ["", "a", "ab", "abc", "user:"] {
            for after in ["", "\n", "xy", ":end"] {
                let text = format!("{before}{value}{after}");
                for engine in [BASE64_STANDARD, BASE64_URL_SAFE] {
                    let output = format!("<{}>", engine.encode(&text));
                    let (cleaned, hidden) = clean(&[("TOKEN", value)], output.as_bytes());
                    assert_eq!(hidden, 1, "{text:?}");
                    // At most the characters that also hold bits of what stands around it.
                    let left = cleaned.replace("[TOKEN hidden]", "");
                    let around = BASE64_STANDARD.encode(format!("{before}{after}")).len();
                    assert!(left.len() <= around + 6, "{cleaned}");
                }
            }
        }
        let (cleaned, _) = clean(
            &[("TOKEN", value)],
            BASE64_STANDARD.encode(value).as_bytes(),
        );
        assert_eq!(cleaned, "[TOKEN hidden]");
    }

    #[test]
    fn broken_lines_should_not_hide_an_encoded_secret() {
        let value = "a-long-made-up-value-".repeat(8);
        let wrapped = |text: String, end: &str| {
            let lines: Vec<_> = text.as_bytes().chunks(60).collect();
            lines.join(end.as_bytes())
        };
        for end in ["\n", "\r\n"] {
            for text in [BASE64_STANDARD.encode(format!("x: {value}")), hex(&value)] {
                // At any column.
                for before in [
                    "",
                    "0123",
                    "0123456789012345678901234567890123456789012345678901234",
                ] {
                    let output = wrapped(format!("{before}{text}"), end);
                    let (cleaned, hidden) = clean(&[("TOKEN", &value)], &output);
                    assert_eq!(hidden, 1, "{cleaned}");
                    assert!(cleaned.len() < before.len() + 30, "{cleaned}");
                }
            }
        }
    }

    #[test]
    fn overlapping_secrets_should_leave_nothing_over() {
        let long = "abcdefgh-12345678";
        let list = [("LONG", long), ("SHORT", "abcdefgh"), ("INNER", "gh-12345")];
        let clean = |output: &str| clean(&list, output.as_bytes());
        assert_eq!(clean(long), ("[LONG hidden]".into(), 1));
        assert_eq!(clean("abcdefgh!"), ("[SHORT hidden]!".into(), 1));
        assert_eq!(clean("gh-12345"), ("[INNER hidden]".into(), 1));
        // One after the other.
        assert_eq!(
            clean("abcdefghabcdefgh"),
            ("[SHORT hidden][SHORT hidden]".into(), 2)
        );
        // One ends in the middle of the next one.
        let list = [("A", "aaaabbbb"), ("B", "bbbbcccc")];
        let both = super::tests::clean(&list, b"-aaaabbbbcccc-");
        assert_eq!(both, ("-[A hidden][B hidden]-".into(), 2));
        // It overlaps itself.
        let list = [("A", "xyxyxyxy")];
        let twice = super::tests::clean(&list, b"xyxyxyxyxy.");
        assert_eq!(twice, ("[A hidden][A hidden].".into(), 2));
    }

    #[test]
    fn every_long_line_of_a_value_should_be_found() {
        let key =
            "-----BEGIN KEY-----\nMIIEvgIBADANBg\n  kqhkiG9w0BAQ \nshort\n-----END KEY-----\n";
        let list = [("KEY", key)];
        assert_eq!(clean(&list, key.as_bytes()), ("[KEY hidden]".into(), 1));
        let output = "1: MIIEvgIBADANBg\n2: kqhkiG9w0BAQ\n3: short\n";
        let expected = "1: [KEY hidden]\n2: [KEY hidden]\n3: short\n";
        assert_eq!(clean(&list, output.as_bytes()), (expected.into(), 2));
        let output = hex("MIIEvgIBADANBg");
        assert_eq!(clean(&list, output.as_bytes()).1, 1);
        // Another system ends its lines in another way.
        let output = key.replace('\n', "\r\n");
        let (cleaned, _) = clean(&list, output.as_bytes());
        assert!(
            !cleaned.contains("MIIE") && !cleaned.contains("kqhk"),
            "{cleaned}"
        );
    }

    #[test]
    fn short_values_and_normal_text_should_stay() {
        let output = b"port 1234567, \xff\xfe and abcdefg\n";
        let same = String::from_utf8_lossy(output).into_owned();
        let list = [("PORT", "1234567"), ("X", "abcdefg"), ("URL", URL)];
        assert_eq!(clean(&list, output), (same.clone(), 0));
        assert_eq!(clean(&[], output), (same, 0));
    }

    #[test]
    fn long_output_should_keep_its_order() {
        let list = secrets(&[("URL", URL)]);
        let mut filter = filter(&list);
        let line = format!("{}{URL}\n", "x".repeat(997));
        let output = line.repeat(500);
        let mut out = Vec::new();
        for piece in output.as_bytes().chunks(70_001) {
            filter.push(piece, &mut out);
        }
        filter.finish(&mut out);
        let expected = format!("{}[URL hidden]\n", "x".repeat(997)).repeat(500);
        assert!(out == expected.as_bytes());
        assert_eq!(filter.hidden(), 500);
    }
}
