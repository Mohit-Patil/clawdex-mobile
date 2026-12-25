//! Parts of a text that are small enough.
//!
//! `start` and `end` count bytes as JSON writes them, where a line break takes two and an escape
//! code six: what they return takes that much of a frame, whatever is in it. `raw_start` and
//! `raw_end` count the bytes in memory.

/// Bytes that `text` takes inside a JSON string.
pub fn encoded_len(text: &str) -> usize {
    text.chars().map(encoded_char).sum()
}

/// The longest start of `text` that takes at most `max` encoded bytes.
pub fn start(text: &str, max: usize) -> &str {
    let mut left = max;
    for (at, char) in text.char_indices() {
        let size = encoded_char(char);
        if size > left {
            return &text[..at];
        }
        left -= size;
    }
    text
}

/// The longest end of `text` that takes at most `max` encoded bytes.
pub fn end(text: &str, max: usize) -> &str {
    let mut left = max;
    for (at, char) in text.char_indices().rev() {
        let size = encoded_char(char);
        if size > left {
            return &text[at + char.len_utf8()..];
        }
        left -= size;
    }
    text
}

/// The longest start of `text` of at most `max` bytes.
pub fn raw_start(text: &str, max: usize) -> &str {
    let mut at = max.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    &text[..at]
}

/// The longest end of `text` of at most `max` bytes.
pub fn raw_end(text: &str, max: usize) -> &str {
    let mut at = text.len().saturating_sub(max);
    while !text.is_char_boundary(at) {
        at += 1;
    }
    &text[at..]
}

fn encoded_char(char: char) -> usize {
    match char {
        '"' | '\\' | '\n' | '\r' | '\t' | '\u{8}' | '\u{c}' => 2,
        '\0'..='\u{1f}' => 6,
        _ => char.len_utf8(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_takes_what_serde_writes() {
        for code in 0..0x300 {
            let text = char::from_u32(code).unwrap().to_string();
            let written = serde_json::to_string(&text).unwrap().len() - 2;
            assert_eq!(encoded_len(&text), written, "{text:?}");
        }
        assert_eq!(encoded_len("\u{20ac}\u{1f600}"), 7);
    }

    #[test]
    fn a_cut_keeps_whole_characters_and_is_never_longer_than_allowed() {
        let text = "a\u{20ac}\n\u{1b}[0m\u{1f600}z";
        for max in 0..=encoded_len(text) + 1 {
            for part in [start(text, max), end(text, max)] {
                assert!(encoded_len(part) <= max);
            }
            for part in [raw_start(text, max), raw_end(text, max)] {
                assert!(part.len() <= max);
            }
            assert!(text.starts_with(start(text, max)) && text.ends_with(end(text, max)));
            assert!(text.starts_with(raw_start(text, max)) && text.ends_with(raw_end(text, max)));
        }
        assert_eq!(start(text, 5), "a\u{20ac}");
        assert_eq!(start(text, 6), "a\u{20ac}\n");
        assert_eq!(end(text, 4), "z");
        assert_eq!(end(text, 5), "\u{1f600}z");
        assert_eq!(raw_start(text, 3), "a");
        assert_eq!(raw_start(text, 4), "a\u{20ac}");
        assert_eq!(raw_end(text, 4), "z");
        assert_eq!(raw_end(text, 5), "\u{1f600}z");
        for whole in [encoded_len(text), usize::MAX] {
            assert_eq!((start(text, whole), end(text, whole)), (text, text));
            assert_eq!((raw_start(text, whole), raw_end(text, whole)), (text, text));
        }
    }
}
