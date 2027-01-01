//! Removes secrets from the output of a command, before anyone stores it, sends it or reads it.
//!
//! For each secret, this looks for the value as it is, as Base64 and as hexadecimal digits. In all
//! three, each character can also be written as in an address (`%2B`, and `+` for a space) or as in
//! a JSON text (`\n`, `\u002b`), in any mixture, because programs do not agree on what they write
//! in this way. Every place in the output is compared. Places that overlap are removed together, so
//! that nothing is left over when one secret is a part of another one.
//!
//! Output comes in pieces of any size. A place is decided only when enough of what follows it is
//! there, so the size of the pieces never changes the result.
//!
//! This prevents accidents. A program that wants to show a secret can always change it into a form
//! that is not in the list.

use std::cmp::Reverse;
use std::collections::HashSet;

use base64::Engine;
use base64::prelude::{BASE64_STANDARD_NO_PAD, BASE64_URL_SAFE_NO_PAD};
use zeroize::{Zeroize, Zeroizing};

use crate::secret::Secret;

/// Shorter values and lines stay, because removing them would damage normal text.
const MIN_LENGTH: usize = 8;
/// How much output is collected between two searches, and so the longest one.
pub const PIECE: usize = 8 * 1024;
/// By so many characters, the forms that can begin at a place are looked up.
const START: usize = 4;
/// When the output was cut, a secret can have begun at its end. Fewer characters than this stay,
/// because nearly every text ends with the first letter of something.
const MIN_BEGUN: usize = 3;

struct Form {
    /// Which secret it belongs to.
    secret: usize,
    /// The first characters of the text.
    start: [char; START],
    text: Zeroizing<String>,
    encoding: Encoding,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Encoding {
    Plain,
    /// Small letters in the form, and any in the output. Programs break long lines of this, so one
    /// line break in the middle does not count.
    Hex,
    /// Lines can be broken, too.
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
    /// How they start.
    starts: HashSet<[char; START]>,
    /// Whether a form starts with this character. All that are not ASCII count as the last one.
    first: [bool; 129],
    /// Output that is not decided yet.
    held: Zeroizing<Vec<u8>>,
    /// How much must follow a place before it can be decided.
    ahead: usize,
    /// How much at the start of `held` belongs to a place that was already removed.
    covered: usize,
    hidden: usize,
    /// For each secret, whether a place was removed for it.
    found: Vec<bool>,
}

/// What a form and a place in the output have in common.
enum Found {
    Nothing,
    /// All of it, up to here. Read in another way, the output can still end inside of it, after so
    /// many characters.
    Whole(usize, Option<usize>),
    /// The output ends after this many characters of it.
    Begun(usize),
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
        forms.sort_by(|a, b| (&*a.text, a.encoding).cmp(&(&*b.text, b.encoding)));
        forms.dedup_by(|a, b| a.text == b.text && a.encoding == b.encoding);
        let mut first = [false; 129];
        for form in &forms {
            first[place_of(form.start[0])] = true;
        }
        let ahead = forms.iter().map(Form::longest).max().unwrap_or(0);
        Self {
            found: vec![false; names.len()],
            names,
            starts: forms.iter().map(|form| form.start).collect(),
            forms,
            first,
            // Never grows, because growing would leave a copy behind.
            held: Zeroizing::new(Vec::with_capacity(ahead + PIECE)),
            ahead,
            covered: 0,
            hidden: 0,
        }
    }

    /// For another output, with the same secrets.
    pub fn start_again(&mut self) {
        self.held.zeroize();
        self.covered = 0;
        self.hidden = 0;
        self.found.fill(false);
    }

    /// How many places were removed so far.
    pub fn hidden(&self) -> usize {
        self.hidden
    }

    /// The names of the secrets that were removed somewhere.
    pub fn found(&self) -> impl Iterator<Item = &str> {
        let all = self.names.iter().zip(&self.found);
        all.filter(|(_, found)| **found).map(|(name, _)| &**name)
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
                self.decide(PIECE, false, out);
            }
        }
    }

    /// Gives what is decided already, without waiting for a full piece. Only what could be the start
    /// of a secret stays. For someone who reads along.
    pub fn flush(&mut self, out: &mut Vec<u8>) {
        let held = self.held.len();
        let decided = (0..held).find(|&at| at >= self.covered && self.may_go_on(at));
        let count = decided.unwrap_or(held);
        if count > 0 {
            self.decide(count, false, out);
        }
    }

    /// Whether more output could still change what is found at this place.
    fn may_go_on(&self, at: usize) -> bool {
        if self.held.len() - at > self.ahead {
            return false;
        }
        self.may_begin(at, at, ['\0'; START], 0, false)
    }

    /// The same for the forms that begin with `count` characters of `start`, which stand between
    /// `at` and `place`, with a line break between them if it is `broken`. Looks forms up, because
    /// someone who reads along waits for this.
    fn may_begin(
        &self,
        at: usize,
        place: usize,
        start: [char; START],
        count: usize,
        broken: bool,
    ) -> bool {
        let held = &self.held[..];
        if count == START {
            let may = |form: &Form| match form.compare(held, at) {
                Found::Begun(_) => true,
                Found::Whole(end, begun) => end == held.len() || begun.is_some(),
                Found::Nothing => false,
            };
            return ways(start).any(|start| self.starting_with(&start).iter().any(may));
        }
        let forms = |broken: bool| {
            let all = ways(start).flat_map(|way| self.starting_with(&way[..count]));
            all.filter(move |form| match form.encoding {
                Encoding::Hex => true,
                // The other way with small letters is not for these.
                _ if form.start[..count] != start[..count] => false,
                Encoding::Plain => !broken,
                Encoding::Base64 { .. } => true,
            })
        };
        if count > 0 && is_break_begun(held, place) && forms(true).next().is_some() {
            return true;
        }
        let next_line = (count > 0).then(|| after_break(held, place)).flatten();
        let next_line = next_line.map(|place| (place, true));
        let mut places = [Some((place, broken)), next_line].into_iter().flatten();
        places.any(|(place, broken)| {
            let rest = &held[place..];
            let can_end = (rest.first()).is_none_or(|c| b"%\\".contains(c) || !c.is_ascii());
            if can_end && rest.len() < LONGEST_CHAR {
                let mut last = None;
                // The same characters stand next to each other.
                let mut next = (forms(broken).map(|form| form.start[count]))
                    .filter(|c| last.replace(*c) != Some(*c));
                if next.any(|c| is_begun(rest, c)) {
                    return true;
                }
            }
            chars_at(held, place).any(|(c, next)| {
                let mut start = start;
                start[count] = c;
                (count > 0 || self.first[place_of(c)])
                    && self.may_begin(at, next, start, count + 1, broken)
            })
        })
    }

    /// Gives the rest. `cut` means that more would have come, so that a secret can have begun at
    /// the end.
    pub fn finish(&mut self, cut: bool, out: &mut Vec<u8>) {
        while !self.held.is_empty() {
            self.decide(PIECE.min(self.held.len()), cut, out);
        }
    }

    /// All of a text at once.
    pub fn clean(&mut self, text: &str) -> String {
        let mut out = Vec::new();
        self.push(text.as_bytes(), &mut out);
        self.finish(false, &mut out);
        String::from_utf8_lossy(&out).into_owned()
    }

    /// The same for a text that was cut, so that a value can have begun at its end.
    pub fn clean_start(&mut self, text: &str) -> String {
        let mut out = Vec::new();
        self.push(text.as_bytes(), &mut out);
        self.finish(true, &mut out);
        String::from_utf8_lossy(&out).into_owned()
    }

    /// Decides the first `count` places of `held`, and forgets them.
    fn decide(&mut self, count: usize, cut: bool, out: &mut Vec<u8>) {
        let mut covered = self.covered;
        for at in 0..count {
            let found = self.longest_at(at, cut);
            if let Some((end, secret)) = found
                && end > covered
            {
                out.extend_from_slice(format!("[{} hidden]", self.names[secret]).as_bytes());
                self.hidden += 1;
                self.found[secret] = true;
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

    /// The end of the longest form that starts here, and its secret. With `cut`, it can go on
    /// after the end of the output.
    fn longest_at(&self, at: usize, cut: bool) -> Option<(usize, usize)> {
        let held = &self.held[..];
        let mut longest = None;
        let mut look = |form: &Form| {
            let end = match form.compare(held, at) {
                Found::Whole(_, Some(count)) | Found::Begun(count) if cut && count >= MIN_BEGUN => {
                    held.len()
                }
                Found::Whole(end, _) => end,
                _ => return,
            };
            longest = longest.max(Some((end, Reverse(form.secret))));
        };
        if !chars_at(held, at).any(|(c, _)| self.first[place_of(c)]) {
            return None;
        }
        if cut && held.len() - at < START * (LONGEST_CHAR + LONGEST_BREAK) {
            // The start can be cut, too.
            self.forms.iter().for_each(look);
        } else {
            // The same start can be read in several ways.
            let mut starts = Vec::new();
            self.each_start(at, ['\0'; START], 0, &mut |start| {
                for start in ways(start) {
                    if self.starts.contains(&start) && !starts.contains(&start) {
                        starts.push(start);
                    }
                }
            });
            for start in starts {
                self.starting_with(&start).iter().for_each(&mut look);
            }
        }
        longest.map(|(end, Reverse(secret))| (end, secret))
    }

    /// Each way to read the first characters at a place.
    fn each_start(
        &self,
        at: usize,
        mut start: [char; START],
        count: usize,
        look: &mut impl FnMut([char; START]),
    ) {
        if count == START {
            return look(start);
        }
        let broken = (count > 0).then(|| after_break(&self.held, at)).flatten();
        for place in [Some(at), broken].into_iter().flatten() {
            for (c, next) in chars_at(&self.held, place) {
                start[count] = c;
                self.each_start(next, start, count + 1, look);
            }
        }
    }

    fn starting_with(&self, start: &[char]) -> &[Form] {
        let begins = |form: &Form| form.start[..start.len()].cmp(start);
        let from = self.forms.partition_point(|form| begins(form).is_lt());
        let forms = &self.forms[from..];
        &forms[..forms.partition_point(|form| begins(form).is_eq())]
    }
}

/// As it is, and with small letters, as in the forms with hexadecimal digits.
fn ways(start: [char; START]) -> impl Iterator<Item = [char; START]> {
    let small = start.map(|c| c.to_ascii_lowercase());
    [Some(start), (small != start).then_some(small)]
        .into_iter()
        .flatten()
}

/// Whether this value is removed, and each line of it, too. A line of brackets is no secret.
pub fn is_removed(value: &Secret) -> bool {
    let says_something = |line: &&str| line.contains(char::is_alphanumeric);
    let mut lines = value.reveal().lines().map(str::trim);
    !parts(value.reveal()).is_empty()
        && lines
            .by_ref()
            .filter(says_something)
            .all(|line| line.chars().count() >= MIN_LENGTH)
}

/// The place of a character in `Filter::first`. Large and small letters have the same one.
fn place_of(c: char) -> usize {
    (c.to_ascii_lowercase() as usize).min(128)
}

impl Form {
    fn new(secret: usize, encoding: Encoding, text: Zeroizing<String>) -> Option<Self> {
        let start: Vec<_> = text.chars().take(START).collect();
        let start = start.try_into().ok()?;
        (text.len() >= MIN_LENGTH).then_some(Self {
            secret,
            start,
            text,
            encoding,
        })
    }

    fn compare(&self, held: &[u8], at: usize) -> Found {
        // The same output can be read in two ways: `\\` is two characters, or one in a JSON text.
        let mut places = vec![at];
        let mut next = Vec::new();
        let mut begun = None;
        for (count, wanted) in self.text.chars().enumerate() {
            for place in places.drain(..) {
                let can_break = count > 0 && self.encoding != Encoding::Plain;
                if can_break && is_break_begun(held, place) {
                    begun = Some(count);
                }
                let broken = can_break.then(|| after_break(held, place)).flatten();
                for place in [Some(place), broken].into_iter().flatten() {
                    let ends = self.step(held, place, wanted, &mut next);
                    if ends {
                        begun = Some(count);
                    }
                }
            }
            next.sort_unstable();
            next.dedup();
            std::mem::swap(&mut places, &mut next);
            if places.is_empty() {
                return begun.map_or(Found::Nothing, Found::Begun);
            }
        }
        let end = places.into_iter().max().unwrap_or(at);
        let end = match self.encoding {
            Encoding::Base64 { open: true } => after_last_digit(held, end),
            _ => end,
        };
        Found::Whole(end, begun)
    }

    /// Adds the places after this character, and says whether the output ends in the middle of it.
    fn step(&self, held: &[u8], place: usize, wanted: char, next: &mut Vec<usize>) -> bool {
        let fits = |c: char| match self.encoding {
            Encoding::Hex => c.eq_ignore_ascii_case(&wanted),
            _ => c == wanted,
        };
        next.extend(
            chars_at(held, place)
                .filter(|(c, _)| fits(*c))
                .map(|(_, end)| end),
        );
        let rest = &held[place..];
        rest.len() < LONGEST_CHAR && is_begun(rest, wanted)
    }

    /// The most that this form can take in the output.
    fn longest(&self) -> usize {
        match self.encoding {
            Encoding::Plain => self.text.chars().map(longest_char).sum(),
            // With a line break after each one, and the end.
            Encoding::Hex | Encoding::Base64 { .. } => {
                self.text.len() * (longest_char('=') + LONGEST_BREAK) + 3 * longest_char('=')
            }
        }
    }
}

/// `\ud83d\ude00` or `%F0%9F%98%80`.
const LONGEST_CHAR: usize = 12;
/// `\u000d\u000a`.
const LONGEST_BREAK: usize = 12;

fn longest_char(c: char) -> usize {
    (6 * c.len_utf16()).max(3 * c.len_utf8())
}

/// What can stand at this place, and where it ends: the character itself, and the one that it means
/// in an address or in a JSON text.
fn chars_at(held: &[u8], at: usize) -> impl Iterator<Item = (char, usize)> {
    let rest = held.get(at..).unwrap_or_default();
    let meant = match rest.first() {
        Some(b'+') => Some((' ', 1)),
        Some(b'%') => from_address(rest),
        Some(b'\\') => from_json(rest),
        _ => None,
    };
    [first_char(rest), meant]
        .into_iter()
        .flatten()
        .map(move |(c, length)| (c, at + length))
}

fn first_char(bytes: &[u8]) -> Option<(char, usize)> {
    let &first = bytes.first()?;
    if first.is_ascii() {
        return Some((first.into(), 1));
    }
    let length = match first {
        0xc0..0xe0 => 2,
        0xe0..0xf0 => 3,
        _ => 4,
    };
    let text = std::str::from_utf8(bytes.get(..length)?).ok()?;
    Some((text.chars().next()?, length))
}

fn hex(digits: &[u8]) -> Option<u32> {
    let all = digits.iter().all(u8::is_ascii_hexdigit);
    let digits = std::str::from_utf8(digits).ok().filter(|_| all)?;
    u32::from_str_radix(digits, 16).ok()
}

/// Reads `%2B`, and all parts of `%C3%B6`.
fn from_address(rest: &[u8]) -> Option<(char, usize)> {
    let mut bytes = Zeroizing::new([0; 4]);
    let mut count = 0;
    for part in rest.chunks(3).take(4) {
        let [b'%', digits @ ..] = part else { break };
        if digits.len() < 2 {
            break;
        }
        let Some(byte) = hex(digits) else { break };
        bytes[count] = u8::try_from(byte).ok()?;
        count += 1;
    }
    let (c, length) = first_char(&bytes[..count])?;
    Some((c, 3 * length))
}

/// Reads `\n`, `\u002b`, and both parts of `\ud83d\ude00`.
fn from_json(rest: &[u8]) -> Option<(char, usize)> {
    let c = match rest.get(1)? {
        b'u' => {
            let unit = |from: usize| match rest.get(from..from + 6)? {
                [b'\\', b'u', digits @ ..] => u16::try_from(hex(digits)?).ok(),
                _ => None,
            };
            let first = unit(0)?;
            let units = [first, unit(6).unwrap_or_default()];
            let c = char::decode_utf16(units).next()?.ok()?;
            return Some((c, 6 * c.len_utf16()));
        }
        b'n' => '\n',
        b'r' => '\r',
        b't' => '\t',
        b'b' => '\u{8}',
        b'f' => '\u{c}',
        &c @ (b'"' | b'\\' | b'/') => c.into(),
        _ => return None,
    };
    Some((c, 2))
}

/// The output ends here, or in the middle of one way to write this character.
fn is_begun(rest: &[u8], wanted: char) -> bool {
    if rest.is_empty() {
        return true;
    }
    let begins = |written: &str| {
        rest.len() < written.len() && written.as_bytes()[..rest.len()].eq_ignore_ascii_case(rest)
    };
    let mut buffer = Zeroizing::new([0; 4]);
    let plain = wanted.encode_utf8(&mut *buffer);
    match rest[0] {
        b'%' => {
            let written: String = plain.bytes().map(|byte| format!("%{byte:02x}")).collect();
            begins(&Zeroizing::new(written))
        }
        // Alone, it can begin all of them.
        b'\\' if rest.len() == 1 => true,
        b'\\' => {
            let units = wanted.encode_utf16(&mut [0; 2]).to_vec();
            let written: String = units.iter().map(|unit| format!("\\u{unit:04x}")).collect();
            begins(&Zeroizing::new(written))
        }
        _ => begins(plain),
    }
}

/// After this character, in any way to write it.
fn after(held: &[u8], place: usize, wanted: char) -> Option<usize> {
    let mut chars = chars_at(held, place);
    chars.find(|(c, _)| *c == wanted).map(|(_, end)| end)
}

/// After one line break, if there is one.
fn after_break(held: &[u8], place: usize) -> Option<usize> {
    let place = after(held, place, '\r').unwrap_or(place);
    after(held, place, '\n')
}

/// The output ends in the middle of a line break.
fn is_break_begun(held: &[u8], place: usize) -> bool {
    let begun = |place: usize, wanted| {
        let rest = &held[place..];
        rest.len() < LONGEST_CHAR && is_begun(rest, wanted)
    };
    let after_first = after(held, place, '\r');
    begun(place, '\r') || begun(place, '\n') || after_first.is_some_and(|place| begun(place, '\n'))
}

/// Base64 can have one more digit that holds a part of the secret, and then up to two `=`.
fn after_last_digit(held: &[u8], mut place: usize) -> usize {
    let after = |place: usize, fits: fn(char) -> bool| {
        let fitting = chars_at(held, place).filter(|(c, _)| fits(*c));
        fitting.map(|(_, end)| end).max()
    };
    let digit = |c: char| c.is_ascii_alphanumeric() || "+/-_".contains(c);
    place = after(place, digit).unwrap_or(place);
    for _ in 0..2 {
        place = after(place, |c| c == '=').unwrap_or(place);
    }
    place
}

/// The value, and each of its lines, when they are long enough. Spaces around them are no secret.
/// As a part of a form, they would only make the search slow.
fn parts(value: &str) -> Vec<&str> {
    let is_long = |part: &&str| part.chars().count() >= MIN_LENGTH;
    let whole = [value.trim(), value].into_iter().find(is_long);
    let lines = value.lines().map(str::trim).filter(is_long);
    let mut parts: Vec<_> = whole.into_iter().chain(lines).collect();
    parts.sort_unstable();
    parts.dedup();
    parts
}

fn add_forms(forms: &mut Vec<Form>, secret: usize, value: &str) {
    let mut add = |encoding, text: String| {
        forms.extend(Form::new(secret, encoding, Zeroizing::new(text)));
    };
    add(Encoding::Plain, value.to_owned());

    let mut digits = String::with_capacity(2 * value.len());
    for byte in value.bytes() {
        digits.extend(
            [byte >> 4, byte & 15].map(|digit| char::from(b"0123456789abcdef"[usize::from(digit)])),
        );
    }
    add(Encoding::Hex, digits);

    // In Base64, the same text looks different at each of three positions. Only the characters that
    // hold nothing but bits of the secret are in the form.
    for engine in [BASE64_STANDARD_NO_PAD, BASE64_URL_SAFE_NO_PAD] {
        for before in 0..3 {
            let padded = Zeroizing::new([&[0; 2][..before], value.as_bytes()].concat());
            let text = Zeroizing::new(engine.encode(&*padded));
            let first = (before * 8).div_ceil(6);
            let last = padded.len() * 8 / 6;
            let open = last < text.len();
            add(Encoding::Base64 { open }, text[first..last].to_owned());
        }
    }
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
            filter.finish(false, &mut out);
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
    fn programs_should_write_characters_as_they_like() {
        for (value, output) in [
            ("my pass~word 99", "my+pass~word+99"),
            ("my pass*word 99", "my+pass%2Aword+99"),
            ("a[b]|c^d \"e\"fgh", "a[b]|c^d%20%22e%22fgh"),
            ("c2VjcmV0LXZhbHVl==", "c2VjcmV0LXZhbHVl\\u003d\\u003D"),
            ("abc+def/ghi+jkl", "abc\\u002Bdef/ghi\\u002bjkl"),
            ("made-up-token", "6D6164652d75702D746f6B656e"),
            ("wörd 😀 value", "w\\u00F6rd%20\\ud83d\\uDE00 value"),
            ("wörd 😀 value", "w%c3%B6rd %F0%9f%98%80+value"),
            ("a\\b\\\\c\\d%41x", "a\\\\b\\\\\\\\c\\d%2541x"),
            ("a\\b\\\\c\\d%41x", "a\\b\\\\c\\d%41x"),
            ("line one\nline two", "line one\\nline two"),
        ] {
            let found = clean(&[("X", value)], format!("<{output}>").as_bytes());
            assert_eq!(found, ("<[X hidden]>".to_owned(), 1), "{output}");
        }
        // Base64 in an address, and with the line breaks of a JSON text.
        let value = "~~~???>>>~~~???>>>~";
        let text = BASE64_STANDARD.encode(value);
        let broken = format!("{}\\n{}", &text[..10], &text[10..]);
        for output in [
            text.replace('+', "%2B")
                .replace('/', "%2f")
                .replace('=', "%3D"),
            text.replace('+', "\\u002B").replace('=', "\\u003d"),
            broken,
        ] {
            let found = clean(&[("X", value)], format!("<{output}>").as_bytes());
            assert_eq!(found, ("<[X hidden]>".to_owned(), 1), "{output}");
        }
    }

    #[test]
    fn line_breaks_can_be_written_in_any_way() {
        let value = "made-up-".repeat(5);
        let text = BASE64_STANDARD.encode(&value);
        let digits: String = value.bytes().map(|byte| format!("{byte:02x}")).collect();
        let list = secrets(&[("X", &value)]);
        for end in [
            "\n",
            "\r\n",
            "\\n",
            "\\r\\n",
            "%0A",
            "%0d%0a",
            "\\u000a",
            "\\u000D\\u000A",
        ] {
            for form in [&text, &digits] {
                let lines: Vec<_> = form
                    .as_bytes()
                    .chunks(20)
                    .map(String::from_utf8_lossy)
                    .collect();
                let output = lines.join(end);
                assert_eq!(
                    clean(&[("X", &value)], output.as_bytes()).0,
                    "[X hidden]",
                    "{end}"
                );
                // Cut in the middle of a break, or anywhere else.
                for cut in 14..=20 + end.len() {
                    let mut filter = filter(&list);
                    let mut out = Vec::new();
                    filter.push(&output.as_bytes()[..cut], &mut out);
                    filter.finish(true, &mut out);
                    assert_eq!(String::from_utf8_lossy(&out), "[X hidden]", "{end} {cut}");
                }
            }
        }
    }

    #[test]
    fn the_start_of_a_secret_should_go_when_the_output_was_cut() {
        let list = secrets(&[("TOKEN", "made-up=töken"), ("OTHER", "something else")]);
        let cut = |output: &str| {
            let mut filter = filter(&list);
            let mut out = Vec::new();
            filter.push(output.as_bytes(), &mut out);
            filter.finish(true, &mut out);
            String::from_utf8_lossy(&out).into_owned()
        };
        for begun in [
            "mad",
            "made-up",
            "made-up=t",
            "made-up%3",
            "made-up%3Dt%C",
            "made-up\\",
            "made-up\\u00",
            "made-up=t\\u00F",
            "6d6164",
            "6D61646",
            "bWFkZS1",
        ] {
            assert_eq!(cut(&format!("x {begun}")), "x [TOKEN hidden]", "{begun}");
        }
        for stays in [
            "x ma",
            "x made-down",
            "x made-up%4",
            "x made-up=t\\n",
            "made it",
        ] {
            assert_eq!(cut(stays), stays);
        }
        assert_eq!(cut("made-up=töken"), "[TOKEN hidden]");
        // Between two bytes of one character.
        let mut filter = filter(&list);
        let mut out = Vec::new();
        filter.push(&"made-up=tö".as_bytes()[..10], &mut out);
        filter.finish(true, &mut out);
        assert!(!out.starts_with(b"made"));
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
        assert_eq!(clean(&list, key.as_bytes()), ("[KEY hidden]\n".into(), 1));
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
    fn a_flush_should_keep_only_what_could_be_a_start() {
        let list = secrets(&[("A", "made-up-token"), ("B", "made-up-token-and-more")]);
        let mut filter = filter(&list);
        let mut step = |text: &str| {
            let mut out = Vec::new();
            filter.push(text.as_bytes(), &mut out);
            filter.flush(&mut out);
            String::from_utf8(out).unwrap()
        };
        assert_eq!(step("one line\n"), "one line\n");
        assert_eq!(step("x made"), "x ");
        assert_eq!(step("-up"), "");
        assert_eq!(step("?\n"), "made-up?\n");
        // It could still become the longer one.
        assert_eq!(step("made-up-token"), "");
        assert_eq!(step("-and-more."), "[B hidden].");
        assert_eq!(step("made-up-token "), "[A hidden] ");
        // In Base64, and in hexadecimal digits.
        assert_eq!(step("= bWFkZS11cC10b2tl"), "= ");
        assert_eq!(step("bg==\n"), "[A hidden]\n");
        assert_eq!(step("6d6164652d75702d746f6b65"), "");
        assert_eq!(step("6e "), "[A hidden] ");
        let mut rest = Vec::new();
        filter.finish(false, &mut rest);
        assert_eq!((rest.as_slice(), filter.hidden()), (&b""[..], 4));
    }

    #[test]
    fn a_flush_should_wait_for_the_longest_way_to_read_a_value() {
        // `%25` is a percent sign in an address, and three characters as it is.
        let list = secrets(&[("A", "made-up-%25")]);
        for (output, clean) in [
            ("made-up-%2525 x", "[A hidden] x"),
            ("made-up-%25 x", "[A hidden] x"),
        ] {
            for split in 1..output.len() {
                let mut filter = filter(&list);
                let mut out = Vec::new();
                filter.push(&output.as_bytes()[..split], &mut out);
                filter.flush(&mut out);
                filter.push(&output.as_bytes()[split..], &mut out);
                filter.finish(false, &mut out);
                assert_eq!(String::from_utf8(out).unwrap(), clean, "{split}");
            }
        }
    }

    #[test]
    fn a_value_with_a_short_line_should_not_count_as_removed() {
        let removed = |value: &str| is_removed(&Secret::new(value.to_owned()));
        assert!(removed("made-up-token"));
        assert!(removed("made-up-token\n\nanother-line\n"));
        assert!(removed("{\n  \"key\": \"made-up\"\n}"));
        assert!(!removed("s3cr3t7"));
        assert!(!removed("made-up-token\nhunter2\nanother-line"));
    }

    /// The slow way, which looks at every form.
    fn may_go_on(filter: &Filter, at: usize) -> bool {
        let held = &filter.held;
        filter
            .forms
            .iter()
            .any(|form| match form.compare(held, at) {
                Found::Begun(_) => true,
                Found::Whole(end, begun) => end == held.len() || begun.is_some(),
                Found::Nothing => false,
            })
    }

    #[test]
    fn looking_forms_up_should_give_the_same_as_looking_at_all() {
        let list = secrets(&[
            ("A", "made-up \"wörd\" +"),
            ("B", "tttttttt\\n%4"),
            ("C", URL),
        ]);
        let value = list[0].1.reveal();
        let coded = BASE64_STANDARD.encode(format!("x{value}"));
        let broken = coded.replace('b', "b\r\n").replace('c', "c\\n");
        let texts = [
            value.to_owned(),
            percent(value, ""),
            hex(value).to_ascii_uppercase(),
            hex(value).replace('7', "%37\n"),
            value.replace('ö', "\\u00f6").replace('"', "\\\""),
            broken,
            coded,
            "tttttttt\\\\n%254".to_owned(),
            "ttttt%74\\u0074t\\n%4 and 50% \\".to_owned(),
        ];
        let mut waits = 0;
        for text in &texts {
            for end in 1..=text.len() {
                let mut filter = filter(&list);
                filter.held.extend_from_slice(&text.as_bytes()[..end]);
                for at in 0..end {
                    let slow = may_go_on(&filter, at);
                    let text = &text.as_bytes()[..end];
                    assert_eq!(
                        filter.may_go_on(at),
                        slow,
                        "{at} of {}",
                        String::from_utf8_lossy(text)
                    );
                    waits += usize::from(slow);
                }
            }
        }
        assert!(waits > 300, "{waits}");
    }

    /// Run it in a release build: `cargo test --release -- --ignored --nocapture a_long_secret`.
    #[test]
    #[ignore = "it only measures"]
    fn a_long_secret_should_not_hold_up_the_output() {
        let noise = |count: usize| -> String {
            let next = |last: &u32| Some(last.wrapping_mul(1_103_515_245).wrapping_add(12_345));
            let numbers = std::iter::successors(Some(7), next);
            let letter =
                |n: u32| char::from(b"ABCDEFGHabcdefgh01234567+/xyzXYZ"[(n >> 16) as usize % 32]);
            numbers.take(count).map(letter).collect()
        };
        let lines = |count: usize, width: usize| -> String {
            let text = noise(count * width);
            let lines: Vec<_> = (0..count).map(|i| &text[i * width..][..width]).collect();
            lines.join("\n")
        };
        for (about, value) in [
            ("40 characters", noise(40)),
            ("26 lines of 64, as in RSA 2048", lines(26, 64)),
            ("51 lines of 64, as in RSA 4096", lines(51, 64)),
            ("3,600 lines of 8", lines(3_600, 8)),
            ("3,600 lines that begin in the same way", {
                let line = |i| format!("same{i:04}");
                (0..3_600).map(line).collect::<Vec<_>>().join("\n")
            }),
        ] {
            let list = secrets(&[("KEY", &value)]);
            let start = std::time::Instant::now();
            let mut filter = filter(&list);
            let made = start.elapsed();
            let output = "some output that says what happens now\n".repeat(4_000);
            let mut out = Vec::new();
            filter.push(
                &output.as_bytes()[..filter.ahead.min(output.len())],
                &mut out,
            );
            let held = filter.held.len();
            let start = std::time::Instant::now();
            filter.flush(&mut out);
            let took = start.elapsed();
            println!("{about}: made in {made:?}, a flush of {held} bytes in {took:?}");
        }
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
        filter.finish(false, &mut out);
        let expected = format!("{}[URL hidden]\n", "x".repeat(997)).repeat(500);
        assert!(out == expected.as_bytes());
        assert_eq!(filter.hidden(), 500);
    }
}
