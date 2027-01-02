//! A page that an agent shows in the chat. `docs/pages.md` is the contract.
//!
//! The app builds it again from parts that it knows, and shows it in a frame that can't run or load
//! anything. What is refused here would not be there, or could make a browser do something before it
//! asks the policy of the page. So the agent hears of it.

use serde::Deserialize;

use crate::describe::visible_line;

/// In bytes.
const MAX_HTML: usize = 256 * 1024;
/// The app counts again, with the copies that `use` makes.
const MAX_ELEMENTS: usize = 5_000;
/// In characters.
const MAX_TITLE: usize = 100;
/// In pixels.
const LOWEST: i64 = 80;
const HIGHEST: i64 = 800;
const USUAL: i64 = 360;

/// What can't be in a page. `MOVING` is not here. The app has the same list, in `page-frame.ts`.
const REFUSED: [&str; 20] = [
    "a",
    "applet",
    "area",
    "audio",
    "base",
    "embed",
    "fencedframe",
    "form",
    "frame",
    "frameset",
    "iframe",
    "link",
    "math",
    "meta",
    "object",
    "portal",
    "script",
    "template",
    "video",
    "webview",
];
/// What moves by itself.
const MOVING: [&str; 7] = [
    "animate",
    "animatecolor",
    "animatemotion",
    "animatetransform",
    "discard",
    "marquee",
    "set",
];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PageCall {
    title: String,
    html: String,
    height: Option<i64>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Page {
    pub title: String,
    pub html: String,
    pub height: i64,
}

impl PageCall {
    /// The error is for the agent.
    pub fn read(self) -> Result<Page, String> {
        let title = visible_line(self.title.trim()).into_owned();
        if title.is_empty() || title.chars().count() > MAX_TITLE {
            return Err(format!("Write a title with 1 to {MAX_TITLE} characters"));
        }
        if self.html.trim().is_empty() {
            return Err("The page is empty".to_owned());
        }
        if self.html.len() > MAX_HTML {
            return Err(format!(
                "The page is too large. It can have at most {} KB",
                MAX_HTML / 1024
            ));
        }
        let starts = self.html.split('<').skip(1);
        let elements = starts.filter(|rest| rest.starts_with(|c: char| c.is_ascii_alphabetic()));
        if elements.count() > MAX_ELEMENTS {
            return Err(format!(
                "The page has too many parts. It can have at most {MAX_ELEMENTS} elements"
            ));
        }
        if let Some(name) = refused(&self.html) {
            return Err(if MOVING.contains(&name) {
                format!("Leave out <{name}>: nothing in a page moves by itself")
            } else {
                format!(
                    "Leave out <{name}>: a page is only HTML with CSS and SVG. It has no scripts, \
                     no links, no forms and no network"
                )
            });
        }
        if self.html.to_ascii_lowercase().contains("attributionsrc") {
            return Err("Leave out attributionsrc: a page has no network".to_owned());
        }
        Ok(Page {
            title,
            // SQLite would end the text there.
            html: self.html.replace('\0', "\u{fffd}"),
            height: self.height.unwrap_or(USUAL).clamp(LOWEST, HIGHEST),
        })
    }
}

/// The first element that can't be in a page. It reads names as a browser does: from the letter after
/// `<` to the next space, `/` or `>`. So it also finds those in a comment, and never misses one.
fn refused(html: &str) -> Option<&'static str> {
    html.split('<').skip(1).find_map(|rest| {
        let name = rest
            .split(['\t', '\n', '\x0c', '\r', ' ', '/', '>'])
            .next()?;
        let mut all = REFUSED.iter().chain(&MOVING);
        all.find(|refused| refused.eq_ignore_ascii_case(name))
            .copied()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(title: &str, html: &str, height: Option<i64>) -> Result<Page, String> {
        let (title, html) = (title.to_owned(), html.to_owned());
        PageCall {
            title,
            html,
            height,
        }
        .read()
    }

    #[test]
    fn a_page_should_keep_its_text_and_get_a_height() {
        let html = "<style>b{color:var(--ok)}</style><b>5 < 6</b><svg><set-up/><article>";
        let page = read(" Sizes ", html, None).unwrap();
        assert_eq!((&*page.title, page.height), ("Sizes", 360));
        assert_eq!(page.html, html);
        for (given, height) in [(0, 80), (-5, 80), (200, 200), (i64::MAX, 800)] {
            assert_eq!(read("x", "x", Some(given)).unwrap().height, height);
        }
        assert_eq!(read("x", "a\0b", None).unwrap().html, "a\u{fffd}b");
        assert_ne!(read("a\u{202e}b", "x", None).unwrap().title, "a\u{202e}b");
    }

    #[test]
    fn what_could_do_something_should_be_refused_by_name() {
        for (html, name) in [
            ("<script>1</script>", "script"),
            ("x<ScRiPt src=y>", "script"),
            ("<svg><a\nhref=x>", "a"),
            ("<svg><a/>", "a"),
            ("<<meta http-equiv=refresh>", "meta"),
            ("<!-- <link rel=preconnect> -->", "link"),
            ("<svg><animateTransform begin=0>", "animatetransform"),
            ("<iframe", "iframe"),
            ("<base\x0chref=x>", "base"),
            ("<div><template shadowrootmode=open>", "template"),
        ] {
            let problem = read("x", html, None).unwrap_err();
            assert!(problem.contains(&format!("<{name}>")), "{html}: {problem}");
        }
        assert!(read("x", "<img AttributionSrc=x>", None).is_err());
        for html in ["</script>", "< script>", "<article>", "<abbr>", "a<b"] {
            assert!(read("x", html, None).is_ok(), "{html}");
        }
    }

    #[test]
    fn wrong_sizes_should_be_refused() {
        assert!(read("  ", "x", None).is_err());
        assert!(read(&"ä".repeat(100), "x", None).is_ok());
        assert!(read(&"ä".repeat(101), "x", None).is_err());
        assert!(read("x", " \n", None).is_err());
        assert!(read("x", &"x".repeat(MAX_HTML), None).is_ok());
        assert!(read("x", &"x".repeat(MAX_HTML + 1), None).is_err());
        assert!(read("x", &"<i></i>< 5".repeat(MAX_ELEMENTS), None).is_ok());
        assert!(read("x", &"<i></i>".repeat(MAX_ELEMENTS + 1), None).is_err());
    }
}
