//! Cuts text and lists so that an answer fits one frame. A cut never splits a character.

use serde::Serialize;

/// What an answer may take of a frame of 262,144 bytes. The rest is for its other fields.
pub(super) const ROOM: usize = 240 * 1024;

/// The start of `text`: at most `bytes`, and at most `room` when it is written as JSON.
pub(super) fn first_part(text: &str, bytes: usize, room: usize) -> &str {
    &text[..fitting(text.chars(), bytes, room)]
}

/// The end of `text`, with the same bounds.
pub(super) fn last_part(text: &str, bytes: usize, room: usize) -> &str {
    &text[text.len() - fitting(text.chars().rev(), bytes, room)..]
}

/// How many bytes of `chars` are within both bounds.
fn fitting(chars: impl Iterator<Item = char>, bytes: usize, room: usize) -> usize {
    let (mut taken, mut size) = (0, 0);
    for char in chars {
        size += json_size(char);
        if taken + char.len_utf8() > bytes || size > room {
            break;
        }
        taken += char.len_utf8();
    }
    taken
}

/// The ends of the two outputs of a program, at most `bytes` of each. Both together fit `room`;
/// what one of them does not need is left to the other.
pub(super) fn last_parts(stdout: &str, stderr: &str, bytes: usize, room: usize) -> [String; 2] {
    let stdout = last_part(stdout, bytes, room);
    let stderr = last_part(stderr, bytes, (room / 2).max(room - written(stdout)));
    let stdout = last_part(stdout, bytes, room - written(stderr));
    [stdout.to_string(), stderr.to_string()]
}

/// The items from the start that fit `ROOM` together when they are written as JSON.
pub(super) fn first_items<T: Serialize>(items: impl IntoIterator<Item = T>) -> Vec<T> {
    let mut size = 0;
    let fits = |item: &T| {
        size += serde_json::to_vec(item).map_or(0, |json| json.len() + 1);
        size <= ROOM
    };
    items.into_iter().take_while(fits).collect()
}

/// The size of `text` in JSON.
pub(super) fn written(text: &str) -> usize {
    text.chars().map(json_size).sum()
}

fn json_size(char: char) -> usize {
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
    fn the_size_of_a_character_is_what_serde_writes() {
        for char in ('\0'..='\u{ff}').chain(['\u{2028}', '\u{fffd}', '\u{1f600}']) {
            let written = serde_json::to_string(&char.to_string()).unwrap();
            assert_eq!(json_size(char), written.len() - 2, "{char:?}");
        }
    }

    #[test]
    fn a_cut_never_splits_a_character() {
        assert_eq!(first_part("aé€", 3, 100), "aé");
        assert_eq!(first_part("aé€", 5, 100), "aé");
        assert_eq!(last_part("€éa", 2, 100), "a");
        assert_eq!(last_part("€éa", 100, 100), "€éa");
    }

    #[test]
    fn a_cut_counts_the_text_as_it_is_sent() {
        assert_eq!(first_part("\n\n\n", 100, 5), "\n\n");
        assert_eq!(last_part("\u{1b}\u{1b}ab", 100, 8), "\u{1b}ab");
    }

    #[test]
    fn one_output_can_use_what_the_other_leaves() {
        let long = "x".repeat(100);
        let sizes =
            |stdout: &str, stderr: &str| last_parts(stdout, stderr, 80, 100).map(|t| t.len());
        assert_eq!(sizes(&long, &long), [50, 50]);
        assert_eq!(sizes(&long, "short"), [80, 5]);
        assert_eq!(sizes("short", &long), [5, 80]);
        assert_eq!(sizes(&long, &long[..30]), [70, 30]);
    }
}
