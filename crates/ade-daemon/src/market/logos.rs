//! The logos of apps that a search found: the picture of their publisher, from its own site or from
//! its account on GitHub. The chosen apps have theirs in the app.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use hyper::header::{ACCEPT, HeaderValue, LOCATION};
use rusqlite::{Connection, OptionalExtension, params};

use super::{Market, Sites};
use crate::agents::lock;
use crate::connected::{Address, Head, Out, Problem, Reach, send, within};
use crate::store::now_ms;

/// How many publishers at once.
pub const AT_ONCE: usize = 6;
const MAX_PICTURE: usize = 128 * 1024;
/// A drawing of an icon. A larger one needs too much memory when it is shown.
const MAX_SIDE: u32 = 1_024;
/// The start of a page, which has the links to its icons.
const MAX_PAGE: usize = 256 * 1024;
const MAX_LINKS: usize = 3;
const MAX_REDIRECTS: usize = 3;
/// For one request, and for everything that is asked about one publisher.
const PATIENCE: Duration = Duration::from_secs(4);
const ALL: Duration = Duration::from_secs(8);
/// Until ADE asks a site again that gave no answer.
const SILENT: Duration = Duration::from_secs(10 * 60);
const MAX_SILENT: usize = 1_000;
/// Until ADE asks again: for a picture, and when there was none.
const OLD: i64 = 30 * 24 * 60 * 60 * 1000;
const OLD_NONE: i64 = 7 * 24 * 60 * 60 * 1000;
const MAX_SAVED: i64 = 500;
const MAX_SAVED_SIZE: i64 = 16 * 1024 * 1024;
const SHAPES: [&str; 17] = [
    "svg",
    "g",
    "defs",
    "title",
    "desc",
    "path",
    "circle",
    "ellipse",
    "rect",
    "line",
    "polyline",
    "polygon",
    "text",
    "tspan",
    "linearGradient",
    "radialGradient",
    "stop",
];
/// Counts the end of each as well.
const MAX_SHAPES: usize = 2_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Logo {
    pub kind: String,
    pub bytes: Vec<u8>,
}

/// What ADE knows about the picture of a publisher.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Known {
    Picture(Logo),
    None,
    /// Its site gave no answer.
    Nothing,
}

impl From<Option<Logo>> for Known {
    fn from(logo: Option<Logo>) -> Self {
        logo.map_or(Self::None, Self::Picture)
    }
}

type Saved = (i64, Option<Logo>);

impl Market {
    /// The picture of who made an app that was found. None for one that says it is somebody else,
    /// or hides something: a picture would only help it.
    pub async fn logo(&self, app: &str) -> Result<Known> {
        let publisher = {
            let lists = lock(self.lists().await?);
            let entry = lists.found.get(app);
            entry
                .filter(|entry| entry.looks_like.is_none() && !entry.hidden)
                .map(|entry| entry.publisher.clone())
        };
        let Some(publisher) = publisher else {
            return Ok(Known::None);
        };
        let fresh = |saved: Option<Saved>| saved.filter(is_fresh).map(|(_, logo)| logo.into());
        if let Some(logo) = fresh(self.saved_logo(&publisher).await?) {
            return Ok(logo);
        }
        let _room = self.logos.acquire().await?;
        // Somebody else asked while this one waited.
        let saved = self.saved_logo(&publisher).await?;
        if let Some(logo) = fresh(saved.clone()) {
            return Ok(logo);
        }
        let old = || saved.and_then(|(_, logo)| logo);
        let or_nothing = |logo: Option<Logo>| logo.map_or(Known::Nothing, Known::Picture);
        if lock(&self.silent)
            .get(&publisher)
            .is_some_and(|since| since.elapsed() < SILENT)
        {
            return Ok(or_nothing(old()));
        }
        let asked = async { Ok(self.sites.logo(&publisher).await) };
        match within(ALL, asked).await {
            Ok(Ok(logo)) => {
                self.keep_logo(publisher, logo.clone()).await?;
                Ok(logo.into())
            }
            _ => {
                let mut silent = lock(&self.silent);
                silent.retain(|_, since| since.elapsed() < SILENT);
                if silent.len() < MAX_SILENT {
                    silent.insert(publisher, Instant::now());
                }
                Ok(or_nothing(old()))
            }
        }
    }

    async fn saved_logo(&self, publisher: &str) -> Result<Option<Saved>> {
        let publisher = publisher.to_owned();
        let read = move |conn: &Connection| {
            let sql = "SELECT read_at, kind, body FROM market_logos WHERE publisher = ?1";
            let row = conn.query_row(sql, [publisher], |row| {
                let kind: Option<String> = row.get(1)?;
                let bytes: Option<Vec<u8>> = row.get(2)?;
                let logo = kind.zip(bytes).map(|(kind, bytes)| Logo { kind, bytes });
                Ok((row.get(0)?, logo))
            });
            Ok(row.optional()?)
        };
        self.store.read(read).await
    }

    async fn keep_logo(&self, publisher: String, logo: Option<Logo>) -> Result<()> {
        let at = now_ms();
        let write = move |conn: &Connection| {
            let (kind, bytes) = logo.map(|logo| (logo.kind, logo.bytes)).unzip();
            conn.execute(
                "INSERT OR REPLACE INTO market_logos (publisher, read_at, kind, body)
                 VALUES (?1, ?2, ?3, ?4)",
                params![publisher, at, kind, bytes],
            )?;
            // The newest stay, up to so many and so much.
            conn.execute(
                "DELETE FROM market_logos WHERE publisher IN (
                     SELECT publisher FROM (
                         SELECT publisher,
                             ROW_NUMBER() OVER newest AS place,
                             SUM(IFNULL(LENGTH(body), 0)) OVER newest AS size
                         FROM market_logos
                         WINDOW newest AS (ORDER BY read_at DESC, publisher
                             ROWS UNBOUNDED PRECEDING)
                     ) WHERE place > ?1 OR size > ?2
                 )",
                params![MAX_SAVED, MAX_SAVED_SIZE],
            )?;
            Ok(())
        };
        self.store.write(write)?.await.context("not saved")?
    }
}

fn is_fresh((at, logo): &Saved) -> bool {
    let most = if logo.is_some() { OLD } else { OLD_NONE };
    (0..most).contains(&(now_ms() - at))
}

impl Sites {
    /// Where a publisher is: its account, or its domain.
    fn place(&self, publisher: &str) -> Place {
        let site = |host: &str| match &self.test {
            Some(test) => format!("{test}/logos/{host}"),
            None => format!("https://{host}"),
        };
        if let Some(account) = publisher.strip_prefix("github.com/") {
            let url = format!("{}/{account}.png?size=96", site("github.com"));
            return Place::Picture(url);
        }
        // And not the domain above: it can be the host of many sites, which is somebody else.
        Place::Site(site(publisher))
    }

    /// Looks at the places where a site has its picture. An error when nobody answered.
    async fn logo(&self, publisher: &str) -> Result<Option<Logo>, Problem> {
        let site = match &self.place(publisher) {
            Place::Picture(url) => return self.picture(url).await,
            Place::Site(site) => site.clone(),
        };
        let mut answers = false;
        let mut last = Problem::Unreachable;
        for name in ["apple-touch-icon.png", "favicon.ico"] {
            match self.picture(&format!("{site}/{name}")).await {
                Ok(Some(logo)) => return Ok(Some(logo)),
                Ok(None) => answers = true,
                // The same place gives no answer to the next question either.
                Err(problem @ Problem::Unreachable) => return Err(problem),
                Err(problem) => last = problem,
            }
        }
        match self.page(&format!("{site}/")).await {
            Ok((page, from)) => {
                answers = true;
                for link in icon_links(&page) {
                    let to = resolved(&from, &link);
                    let Some(to) = to else { continue };
                    if let Ok(Some(logo)) = self.picture(&to).await {
                        return Ok(Some(logo));
                    }
                }
            }
            Err(Problem::Strange) => answers = true,
            Err(problem) => last = problem,
        }
        if answers { Ok(None) } else { Err(last) }
    }

    /// Nothing when there is something else, or nothing.
    async fn picture(&self, url: &str) -> Result<Option<Logo>, Problem> {
        let read = async {
            let Some((head, _)) = self.open(url, "image/*").await? else {
                return Ok(None);
            };
            let Ok(bytes) = head.bytes(MAX_PICTURE).await else {
                return Ok(None);
            };
            Ok(picture_kind(&bytes).map(|kind| Logo {
                kind: kind.to_owned(),
                bytes,
            }))
        };
        within(PATIENCE, read).await
    }

    /// The start of a page, with its address.
    async fn page(&self, url: &str) -> Result<(String, Address), Problem> {
        let read = async {
            let (mut head, from) =
                { self.open(url, "text/html").await? }.ok_or(Problem::Strange)?;
            let mut page = Vec::new();
            while page.len() < MAX_PAGE
                && let Some(piece) = head.piece().await?
            {
                page.extend_from_slice(&piece[..piece.len().min(MAX_PAGE - page.len())]);
            }
            Ok((String::from_utf8_lossy(&page).into_owned(), from))
        };
        within(PATIENCE, read).await
    }

    /// Follows redirects to public places. Nothing when the answer is anything but a page.
    async fn open(
        &self,
        url: &str,
        kind: &'static str,
    ) -> Result<Option<(Head, Address)>, Problem> {
        let mut address = Address::read(url).map_err(|_| Problem::Strange)?;
        for _ in 0..=MAX_REDIRECTS {
            let Some(reach) = self.reach(&address) else {
                return Ok(None);
            };
            if reach == Reach::Public && has_port(&address.origin()) {
                return Ok(None);
            }
            let mut out = Out::get(&address, reach);
            out.headers.insert(ACCEPT, HeaderValue::from_static(kind));
            let head = send(out).await?;
            if head.status.is_redirection() {
                let to = head.header(&LOCATION).and_then(|to| address.redirected(to));
                let Some(to) = to else { return Ok(None) };
                address = to;
                continue;
            }
            if head.status.is_server_error() || head.status.as_u16() == 429 {
                return Err(Problem::Busy);
            }
            return Ok((head.status.as_u16() == 200).then_some((head, address)));
        }
        Ok(None)
    }
}

/// Whether an address names a port of its own. A website needs none.
fn has_port(origin: &str) -> bool {
    let host = origin.trim_start_matches("https://");
    host.rsplit_once(':')
        .is_some_and(|(_, port)| !port.ends_with(']') && port != "443")
}

#[derive(Debug, PartialEq, Eq)]
enum Place {
    Picture(String),
    Site(String),
}

/// The address that a link of this page means.
fn resolved(from: &Address, link: &str) -> Option<String> {
    let to = match link {
        _ if link.starts_with("//") => format!("https:{link}"),
        _ if link.starts_with('/') => format!("{}{link}", from.origin()),
        _ if link.starts_with("https://") || link.starts_with("http://") => link.to_owned(),
        // Such as `data:`.
        _ if link
            .split(['/', '?'])
            .next()
            .unwrap_or_default()
            .contains(':') =>
        {
            return None;
        }
        _ => {
            let folder = from
                .path()
                .rsplit_once('/')
                .map_or("", |(folder, _)| folder);
            let link = link.trim_start_matches("./");
            format!("{}{folder}/{link}", from.origin())
        }
    };
    let to = to.split('#').next().unwrap_or_default();
    Some(Address::read(to).ok()?.to_string())
}

/// The links to icons in the start of a page, with the best ones first. This reads no more of HTML
/// than it has to.
fn icon_links(page: &str) -> Vec<String> {
    let mut found = BTreeSet::new();
    let mut rest = page;
    while let Some(start) = find_tag(rest, "<link") {
        rest = &rest[start + "<link".len()..];
        let (mut rel, mut href, mut size) = (String::new(), String::new(), 0);
        while let Some((name, value, after)) = attribute(rest) {
            rest = after;
            match &*name {
                "rel" => rel = value.to_ascii_lowercase(),
                "href" => href = value.trim().replace("&amp;", "&"),
                "sizes" => {
                    let side = value.split(['x', 'X']).next().unwrap_or_default();
                    size = side.parse::<u32>().unwrap_or(0);
                }
                _ => {}
            }
        }
        let kind = |kind: &str| rel.split_ascii_whitespace().any(|rel| rel == kind);
        if href.is_empty() || !(kind("icon") || kind("apple-touch-icon")) {
            continue;
        }
        // The ones for a phone have a background. Then those that are large enough.
        let order = if kind("apple-touch-icon") {
            0
        } else if size >= 48 {
            1
        } else {
            2
        };
        found.insert((order, found.len(), href));
    }
    let links = found.into_iter().map(|(.., href)| href);
    links.take(MAX_LINKS).collect()
}

fn find_tag(text: &str, tag: &str) -> Option<usize> {
    let (text, tag) = (text.as_bytes(), tag.as_bytes());
    { text.windows(tag.len() + 1) }.position(|part| {
        part[..tag.len()].eq_ignore_ascii_case(tag)
            && (part[tag.len()].is_ascii_whitespace() || part[tag.len()] == b'/')
    })
}

/// The next attribute of a tag, and what follows it. Nothing at the end of the tag.
fn attribute(text: &str) -> Option<(String, &str, &str)> {
    let text = text.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == '/');
    let end = text.find(|c: char| c.is_ascii_whitespace() || "=>/".contains(c))?;
    if end == 0 && !text.starts_with('=') {
        return None;
    }
    let name = text[..end].to_ascii_lowercase();
    let rest = text[end..].trim_start();
    let Some(value) = rest.strip_prefix('=') else {
        return Some((name, "", rest));
    };
    let value = value.trim_start();
    for quote in ['"', '\''] {
        if let Some(value) = value.strip_prefix(quote) {
            let (value, rest) = value.split_once(quote)?;
            return Some((name, value, rest));
        }
    }
    let end = value.find(|c: char| c.is_ascii_whitespace() || c == '>')?;
    Some((name, &value[..end], &value[end..]))
}

/// Which kind of picture this is, by what is in it and not by what its server says. Nothing for a
/// picture that is too large, that moves, or that ADE doesn't know.
fn picture_kind(bytes: &[u8]) -> Option<&'static str> {
    let fits = |(width, height): (u32, u32)| {
        let fits = |side| (1..=MAX_SIDE).contains(&side);
        fits(width) && fits(height)
    };
    if let Some(sides) = png_sides(bytes) {
        let moves = bytes.windows(4).any(|part| part == b"acTL");
        return (fits(sides) && !moves).then_some("image/png");
    }
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        return jpeg_sides(bytes)
            .filter(|sides| fits(*sides))
            .map(|_| "image/jpeg");
    }
    if bytes.starts_with(b"RIFF") && bytes.get(8..12)? == b"WEBP" {
        return webp_sides(bytes)
            .filter(|sides| fits(*sides))
            .map(|_| "image/webp");
    }
    if bytes.starts_with(&[0, 0, 1, 0]) {
        return is_ico(bytes).then_some("image/x-icon");
    }
    None
}

fn big(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn little(bytes: &[u8], at: usize, len: usize) -> Option<u32> {
    let part = bytes.get(at..at + len)?;
    Some(
        part.iter()
            .rev()
            .fold(0, |sum, byte| (sum << 8) | u32::from(*byte)),
    )
}

fn png_sides(bytes: &[u8]) -> Option<(u32, u32)> {
    let is_png = bytes.starts_with(b"\x89PNG\r\n\x1a\n") && bytes.get(12..16)? == b"IHDR";
    is_png.then_some((big(bytes, 16)?, big(bytes, 20)?))
}

/// From the header of its frame, which comes after other parts.
fn jpeg_sides(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut at = 2;
    loop {
        if *bytes.get(at)? != 0xff {
            return None;
        }
        let kind = *bytes.get(at + 1)?;
        if kind == 0xff {
            at += 1;
            continue;
        }
        let length = usize::from(u16::from_be_bytes(
            bytes.get(at + 2..at + 4)?.try_into().ok()?,
        ));
        if (0xc0..=0xcf).contains(&kind) && ![0xc4, 0xc8, 0xcc].contains(&kind) {
            let side = |at| {
                let part = bytes.get(at..at + 2)?;
                Some(u32::from(u16::from_be_bytes(part.try_into().ok()?)))
            };
            return Some((side(at + 7)?, side(at + 5)?));
        }
        // Parts without a length, which a browser skips, and the picture itself before its size.
        if matches!(kind, 0x00 | 0x01 | 0xd0..=0xda) || length < 2 {
            return None;
        }
        at += 2 + length;
    }
}

fn webp_sides(bytes: &[u8]) -> Option<(u32, u32)> {
    match bytes.get(12..16)? {
        b"VP8X" => {
            let moves = bytes.get(20)? & 0b10 != 0;
            (!moves).then_some((little(bytes, 24, 3)? + 1, little(bytes, 27, 3)? + 1))
        }
        b"VP8 " => Some((
            little(bytes, 26, 2)? & 0x3fff,
            little(bytes, 28, 2)? & 0x3fff,
        )),
        b"VP8L" => {
            let sides = little(bytes, 21, 4)?;
            Some(((sides & 0x3fff) + 1, ((sides >> 14) & 0x3fff) + 1))
        }
        _ => None,
    }
}

/// Each picture in it has at most 256 points at a side, and says so itself too.
fn is_ico(bytes: &[u8]) -> bool {
    let count = little(bytes, 4, 2).unwrap_or(0) as usize;
    let fits = |entry: usize| {
        let at = little(bytes, 6 + entry * 16 + 12, 4)? as usize;
        let inner = bytes.get(at..)?;
        let (width, height) = match png_sides(inner) {
            Some(sides) => sides,
            // A bitmap has its mask below, so it is twice as high.
            None => (little(inner, 4, 4)?, little(inner, 8, 4)? / 2),
        };
        Some((1..=256).contains(&width) && (1..=256).contains(&height))
    };
    (1..=20).contains(&count) && (0..count).all(|entry| fits(entry).unwrap_or(false))
}

/// Whether a drawing from the registry has only simple shapes. Others can hold the page for
/// minutes with a few lines, such as copies of copies, or can move forever.
pub fn is_plain_drawing(svg: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(svg) else {
        return false;
    };
    let mut shapes = 0;
    let simple = text.split('<').skip(1).all(|tag| {
        let name = tag.trim_start_matches('/');
        let end = name.find(|c: char| c.is_whitespace() || "/>".contains(c));
        let name = &name[..end.unwrap_or(name.len())];
        shapes += 1;
        SHAPES.contains(&name) || ["?xml", "!DOCTYPE"].contains(&name) || name.starts_with("!--")
    });
    simple && shapes <= MAX_SHAPES && !text.contains("filter")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        png.extend(width.to_be_bytes());
        png.extend(height.to_be_bytes());
        png
    }

    #[test]
    fn a_picture_should_be_known_by_what_is_in_it() {
        assert_eq!(picture_kind(&png(180, 180)), Some("image/png"));
        assert_eq!(picture_kind(&png(60_000, 180)), None);
        assert_eq!(picture_kind(&png(0, 180)), None);
        assert_eq!(
            picture_kind(&[png(180, 180), b"acTL".to_vec()].concat()),
            None
        );
        let jpeg = |side: u16| {
            let mut jpeg = vec![0xff, 0xd8, 0xff, 0xe0, 0, 4, 1, 2, 0xff, 0xc0, 0, 17, 8];
            jpeg.extend([side.to_be_bytes(), side.to_be_bytes()].concat());
            jpeg
        };
        assert_eq!(picture_kind(&jpeg(96)), Some("image/jpeg"));
        assert_eq!(picture_kind(&jpeg(9_600)), None);
        assert_eq!(picture_kind(&jpeg(96)[..10]), None);
        let webp = |flags: u8| {
            let mut webp = b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0".to_vec();
            webp.extend([flags, 0, 0, 0, 95, 0, 0, 95, 0, 0]);
            webp
        };
        assert_eq!(picture_kind(&webp(0)), Some("image/webp"));
        assert_eq!(picture_kind(&webp(0b10)), None);
        let ico = |inner: &[u8]| {
            let mut ico = vec![0, 0, 1, 0, 1, 0, 32, 32, 0, 0, 1, 0, 32, 0, 0, 0, 0, 0];
            ico.extend([22, 0, 0, 0]);
            ico.extend(inner);
            ico
        };
        assert_eq!(picture_kind(&ico(&png(32, 32))), Some("image/x-icon"));
        assert_eq!(picture_kind(&ico(&png(32_000, 32))), None);
        let bitmap = [[40_u32, 32, 64].map(u32::to_le_bytes).concat()].concat();
        assert_eq!(picture_kind(&ico(&bitmap)), Some("image/x-icon"));
        assert_eq!(picture_kind(b"<html>not found</html>"), None);
        assert_eq!(picture_kind(b""), None);
    }

    #[test]
    fn a_picture_should_not_hide_its_size() {
        // Parts without a length, which a browser skips. The size behind them is not the real one.
        for part in [0x00, 0x01, 0xd0, 0xd7, 0xd8, 0xd9] {
            let mut jpeg = vec![0xff, 0xd8, 0xff, part, 0xff, 0xdb, 0, 2];
            jpeg.resize(4 + 0xffdb, 0);
            jpeg.extend([0xff, 0xc0, 0, 17, 8, 0, 64, 0, 64]);
            assert_eq!(picture_kind(&jpeg), None, "{part:x}");
        }
        // A drawing can hold the page for minutes, so none is taken from a publisher.
        assert_eq!(picture_kind(b"<svg><path d=\"M0 0\"/></svg>"), None);
    }

    #[test]
    fn a_drawing_of_the_registry_should_be_plain() {
        let is_plain = |inside: &str| is_plain_drawing(format!("<svg>{inside}</svg>").as_bytes());
        assert!(is_plain("<!-- a --><g fill='none'><path d=\"M0 0\"/></g>"));
        for wrong in [
            "<use href='#a'/>",
            "<s:use href='#a'/>",
            "<s:animate/>",
            "<animate/>",
            "<style>a{}</style>",
            "<image href='data:image/png;base64,AA'/>",
            "<g style='filter:blur(9px)'/>",
            "<![CDATA[<use/>]]>",
        ] {
            assert!(!is_plain(wrong), "{wrong}");
        }
        assert!(!is_plain(&"<g/>".repeat(MAX_SHAPES)));
        assert!(!is_plain_drawing(b"<!DOCTYPE svg [<!ENTITY a 'b'>]><svg/>"));
    }

    #[test]
    fn the_icons_of_a_page_should_be_found() {
        let page = "<HTML><head><link rel=stylesheet href=a.css><linkx rel=icon href=no>
            <link rel=\"shortcut icon\" href='/small.ico'/>
            <LINK sizes=\"96x96\" REL=icon HREF=\"/i.png?a=1&amp;b=2\">
            <link rel='apple-touch-icon' href=\"touch.png\"><link rel=icon href>
            <link rel=mask-icon href=mask.svg><link rel=\"icon\" href=\"late.png\"";
        assert_eq!(
            icon_links(page),
            ["touch.png", "/i.png?a=1&b=2", "/small.ico"]
        );
        assert!(icon_links("<link").is_empty());
        assert!(icon_links("<link rel=\"icon").is_empty());
        assert!(icon_links("<link = = > <link \u{e9}>").is_empty());
    }

    #[test]
    fn a_link_should_lead_where_the_page_means() {
        let from = Address::read("https://acme.example/en/start").unwrap();
        let to = |link: &str| resolved(&from, link).unwrap_or_default();
        assert_eq!(to("icon.png"), "https://acme.example/en/icon.png");
        assert_eq!(to("./icon.png"), "https://acme.example/en/icon.png");
        assert_eq!(to("/icon.png#x"), "https://acme.example/icon.png");
        assert_eq!(to("//cdn.example/i.svg"), "https://cdn.example/i.svg");
        assert_eq!(to("https://cdn.example/i.svg"), "https://cdn.example/i.svg");
        for wrong in [
            "data:image/png;base64,AA",
            "javascript:1",
            "http://acme.example/i",
            "../i",
        ] {
            assert_eq!(to(wrong), "", "{wrong}");
        }
    }

    #[test]
    fn a_publisher_should_be_asked_at_its_own_place() {
        let sites = Sites::new(None).unwrap();
        let site = |host: &str| Place::Site(format!("https://{host}"));
        assert_eq!(sites.place("mcp.acme.example"), site("mcp.acme.example"));
        let picture = Place::Picture("https://github.com/acme.png?size=96".to_owned());
        assert_eq!(sites.place("github.com/acme"), picture);
        for (origin, own) in [
            ("https://acme.example", false),
            ("https://acme.example:443", false),
            ("https://[2001:db8::1]", false),
            ("https://acme.example:8443", true),
            ("https://[2001:db8::1]:22", true),
        ] {
            assert_eq!(has_port(origin), own, "{origin}");
        }
    }
}
