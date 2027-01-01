//! Comments of the user on places in an image. `docs/image-comments.md` is the contract.

use serde::{Deserialize, Serialize};

use crate::describe::visible_line;
use crate::model::Image;

const MAX_COMMENTS: usize = 20;
const MAX_TEXT: usize = 2_000;
/// The whole width or height of an image.
const WHOLE: u16 = 1_000;

/// The numbers are in thousandths of the width and height of the image, from its top left corner.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Comment {
    /// The id of an image in the same message.
    pub image: String,
    pub x: u16,
    pub y: u16,
    /// A point has no size.
    pub width: u16,
    pub height: u16,
    pub text: String,
}

/// Says what is wrong with the comments of a message.
pub fn check(comments: &[Comment], images: &[String]) -> Result<(), String> {
    if comments.len() > MAX_COMMENTS {
        return Err(format!(
            "At most {MAX_COMMENTS} comments fit in one message"
        ));
    }
    for comment in comments {
        let ends = [(comment.x, comment.width), (comment.y, comment.height)];
        if ends
            .iter()
            .any(|(at, size)| at.saturating_add(*size) > WHOLE)
        {
            return Err("A comment is outside of its image".to_owned());
        }
        if !images.contains(&comment.image) {
            return Err("A comment is on an image that is not in the message".to_owned());
        }
        if comment.text.trim().is_empty() {
            return Err("A comment has no words".to_owned());
        }
        if comment.text.chars().count() > MAX_TEXT {
            return Err(format!("A comment has more than {MAX_TEXT} characters"));
        }
    }
    Ok(())
}

/// The comments on one image, in words for the agent.
pub fn for_agent(image: &Image, comments: &[Comment]) -> Option<String> {
    let mut lines = vec![format!(
        "Comments of the user on the image \"{}\" ({} × {} pixels). The places are in percent of its width and height, from its top left corner.",
        visible_line(&image.name),
        image.width,
        image.height
    )];
    let here = comments.iter().filter(|comment| comment.image == image.id);
    for (number, comment) in here.enumerate() {
        lines.push(format!(
            "{}. {}: {}",
            number + 1,
            place(comment),
            comment.text.trim()
        ));
    }
    (lines.len() > 1).then(|| lines.join("\n"))
}

fn place(comment: &Comment) -> String {
    let Comment {
        x,
        y,
        width,
        height,
        ..
    } = *comment;
    // Which third the middle is in.
    let third = |at: u16, size: u16| usize::from((at + size / 2) * 3 / (WHOLE + 1));
    let words = match (third(y, height), third(x, width)) {
        (0, 0) => "at the top left",
        (0, 1) => "at the top",
        (0, _) => "at the top right",
        (1, 0) => "at the left",
        (1, 1) => "in the middle",
        (1, _) => "at the right",
        (_, 0) => "at the bottom left",
        (_, 1) => "at the bottom",
        _ => "at the bottom right",
    };
    let percent = |value: u16| match (value / 10, value % 10) {
        (whole, 0) => format!("{whole}%"),
        (whole, tenth) => format!("{whole}.{tenth}%"),
    };
    if width == 0 && height == 0 {
        let (x, y) = (percent(x), percent(y));
        return format!("The point {words}, {x} across and {y} down");
    }
    format!(
        "The area {words}, from {} to {} across and from {} to {} down",
        percent(x),
        percent(x + width),
        percent(y),
        percent(y + height)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ImageKind;

    fn comment(x: u16, y: u16, width: u16, height: u16) -> Comment {
        Comment {
            image: "a".to_owned(),
            x,
            y,
            width,
            height,
            text: " Larger ".to_owned(),
        }
    }

    #[test]
    fn an_agent_should_read_the_place_in_words_and_percent() {
        let image = Image {
            id: "a".to_owned(),
            kind: ImageKind::Png,
            width: 390,
            height: 844,
            bytes: 1,
            name: "checkout\nafter.png".to_owned(),
        };
        let other = Comment {
            image: "b".to_owned(),
            ..comment(0, 0, 0, 0)
        };
        let comments = [
            other.clone(),
            comment(33, 882, 930, 85),
            comment(1_000, 0, 0, 0),
            comment(500, 500, 0, 0),
        ];
        let text = for_agent(&image, &comments).unwrap();
        let lines: Vec<_> = text.lines().collect();
        assert_eq!(lines.len(), 4, "{text}");
        assert!(lines[0].contains("(390 × 844 pixels)"));
        assert_eq!(
            lines[1..],
            [
                "1. The area at the bottom, from 3.3% to 96.3% across and from 88.2% to 96.7% down: Larger",
                "2. The point at the top right, 100% across and 0% down: Larger",
                "3. The point in the middle, 50% across and 50% down: Larger",
            ]
        );
        assert_eq!(for_agent(&image, &[other]), None);
    }

    #[test]
    fn a_comment_should_be_on_an_image_of_the_message() {
        let images = ["a".to_owned()];
        assert_eq!(check(&[comment(0, 0, 1_000, 1_000)], &images), Ok(()));
        let long = Comment {
            text: "x".repeat(2_001),
            ..comment(0, 0, 0, 0)
        };
        let empty = Comment {
            text: " \n".to_owned(),
            ..comment(0, 0, 0, 0)
        };
        for wrong in [
            comment(1, 0, 1_000, 0),
            comment(0, u16::MAX, 0, 9),
            long,
            empty,
        ] {
            assert!(check(&[wrong], &images).is_err());
        }
        assert!(check(&[comment(0, 0, 0, 0)], &[]).is_err());
        assert!(check(&vec![comment(0, 0, 0, 0); 21], &images).is_err());
    }
}
