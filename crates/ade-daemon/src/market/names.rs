//! Names that look like another one. This finds the simple tricks, and not each one.

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// Words that change nothing about what a name claims to be.
const WORDS: &[&str] = &[
    "mcp", "server", "app", "official", "remote", "the", "cli", "agent", "acp", "code", "inc",
];

/// Letters of other alphabets, and numbers, that look like a letter of this one.
fn looks_like(c: char) -> char {
    match c {
        '0' | 'ο' | 'о' | 'օ' | 'σ' => 'o',
        '1' | '|' | 'ı' | 'ι' | 'і' | 'ӏ' | 'ľ' | 'ł' | 'l' => 'i',
        '3' | 'е' | 'ε' | 'є' | 'ҽ' => 'e',
        '4' | 'а' | 'α' | 'ɑ' => 'a',
        '5' | 'ѕ' | '$' => 's',
        '7' | 'т' | 'τ' => 't',
        '8' | 'в' | 'β' => 'b',
        'с' | 'ϲ' | 'ç' => 'c',
        'ԁ' | 'đ' => 'd',
        'ɡ' | 'ց' => 'g',
        'һ' | 'н' | 'η' => 'h',
        'ј' => 'j',
        'к' | 'κ' => 'k',
        'м' | 'μ' => 'm',
        'п' | 'ո' | 'ν' => 'n',
        'р' | 'ρ' => 'p',
        'ԛ' => 'q',
        'г' | 'ґ' => 'r',
        'υ' | 'ս' | 'ц' => 'u',
        'ѵ' => 'v',
        'ԝ' | 'ω' | 'ш' => 'w',
        'х' | 'χ' => 'x',
        'у' | 'ү' | 'γ' => 'y',
        'ø' => 'o',
        c => c,
    }
}

/// What is left of a name when everything is gone that an eye can miss. Empty when nothing is.
pub fn bones(name: &str) -> String {
    let plain: String = without_codes(name)
        .nfkd()
        .filter(|c| !is_combining_mark(*c))
        .flat_map(char::to_lowercase)
        .map(looks_like)
        .collect();
    let words = plain.split(|c: char| !c.is_alphanumeric());
    let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
    let is_plain = |word: &&str| !WORDS.iter().any(|known| bare(known) == **word);
    let telling: String = words.iter().copied().filter(is_plain).collect();
    // A name that has nothing else, such as "Code".
    if telling.is_empty() {
        words.concat()
    } else {
        telling
    }
}

/// Hidden characters are codes here, such as `<U+200B>`.
fn without_codes(name: &str) -> String {
    let mut left = name;
    let mut clean = String::new();
    while let Some((before, code)) = left.split_once("<U+") {
        clean.push_str(before);
        left = code.split_once('>').map_or("", |(_, after)| after);
    }
    clean + left
}

/// A word of the list above, as it looks after the same change.
fn bare(word: &str) -> String {
    word.chars().map(looks_like).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_look_the_same_should_be_the_same() {
        for (one, other) in [
            ("Notion", "nоtiоn"),
            ("Notion", "N0tion MCP"),
            ("Notion", "Notion\u{301} (official)"),
            ("Linear", "Iinear"),
            ("Linear", "L-i-n-e-a-r"),
            ("GitHub", "Git Hub MCP Server"),
            ("GitLab", "ＧｉｔＬａｂ"),
            ("Claude", "Claude Code"),
            ("Codex CLI", "сodex"),
            ("Notion", "Not<U+200B>i<U+2060>on"),
        ] {
            assert_eq!(bones(one), bones(other), "{one} {other}");
        }
        for (one, other) in [("Notion", "Motion"), ("Neon", "Neo"), ("Exa", "Exam")] {
            assert_ne!(bones(one), bones(other), "{one} {other}");
        }
        assert_eq!(bones("Code"), "code");
        assert_eq!(bones(" - "), "");
    }
}
