//! Makes the text of an error fit to be shown on a phone (design, section 7.13).

const MAX_LENGTH: usize = 300;
/// So much of a text is looked at. A message can be as long as a line of the agent.
const MAX_READ: usize = 10 * MAX_LENGTH;

/// The first sentence, without colour codes and without paths: they name the person and the folders
/// of the computer. Empty when the text says nothing.
pub(super) fn first_sentence(text: &str) -> String {
    let start: String = text.trim_start().chars().take(MAX_READ).collect();
    let text = without_codes(&start);
    let line = text.lines().map(str::trim).find(|line| !line.is_empty());
    let line = line.unwrap_or_default();
    let end = [". ", "! ", "? "].iter().filter_map(|end| line.find(end));
    let sentence = without_paths(&line[..end.min().map_or(line.len(), |end| end + 1)]);
    if sentence.chars().count() <= MAX_LENGTH {
        return sentence;
    }
    let start: String = sentence.chars().take(MAX_LENGTH - 1).collect();
    format!("{start}…")
}

/// What a program wrote to stderr before it ended, as one sentence. Node starts with a place in the
/// code, so a line that begins with an error says more than the first one.
pub(super) fn last_words(stderr: &str) -> String {
    let is_error = |line: &&str| {
        let word = line.split([' ', ':']).next().unwrap_or_default();
        word.to_ascii_lowercase().ends_with("error")
    };
    first_sentence(stderr.lines().find(is_error).unwrap_or(stderr))
}

fn without_codes(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(char) = chars.next() {
        match char {
            // A code is `ESC [`, numbers and a letter. Others are two characters long.
            '\u{1b}' => {
                if chars.next() == Some('[') {
                    chars.by_ref().find(char::is_ascii_alphabetic);
                }
            }
            '\n' => plain.push(char),
            '\t' => plain.push(' '),
            char if char.is_control() => {}
            char => plain.push(char),
        }
    }
    plain
}

/// `open '/Users/ann/My notes/a.txt'` becomes `open '…'`.
fn without_paths(text: &str) -> String {
    let mut clean = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(char) = rest.chars().next() {
        // In the middle of a word it is an address or `and/or`.
        let before = clean.chars().next_back().unwrap_or(' ');
        let word = word(rest, before);
        if " '\"`([{<=:,".contains(before) && is_path(word) {
            clean.push('…');
            rest = &rest[word.len()..];
        } else {
            clean.push(char);
            rest = &rest[char.len_utf8()..];
        }
    }
    clean
}

/// The start of the text up to where a path would end: at the closing quote, or else at a space. So
/// the rest of a path with spaces stays when nobody quoted it.
fn word(text: &str, before: char) -> &str {
    if let Some(end) = "'\"`".contains(before).then(|| text.find(before)).flatten() {
        return &text[..end];
    }
    let end = text.find([' ', '\'', '"', '`', ')', ']', '}', '>', ',', ';']);
    end.map_or(text, |end| &text[..end])
        .trim_end_matches(['.', ':'])
}

/// `/review` is a command and `//host/page` is what follows `https:`.
fn is_path(text: &str) -> bool {
    let unix = text.starts_with('/') && !text.starts_with("//") && text[1..].contains('/');
    let mut start = text.chars();
    let drive = start.next().is_some_and(|char| char.is_ascii_alphabetic())
        && start.next() == Some(':')
        && matches!(start.next(), Some('\\' | '/'));
    unix || drive
        || ["~/", "file:/", r"\\"]
            .iter()
            .any(|path| text.starts_with(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_answer_is_cut_to_its_first_sentence() {
        for (text, sentence) in [
            ("Mode not found: nope", "Mode not found: nope"),
            (
                "You've hit your usage limit. Visit https://example.com/usage to buy more.",
                "You've hit your usage limit.",
            ),
            (
                "It ran out of memory. The agent starts it again.\nWARNING: no aliases",
                "It ran out of memory.",
            ),
            (
                "\n\n  Error: boom!\n    at run (app.js:1)\n",
                "Error: boom!",
            ),
            ("Version 1.2.3 is too old", "Version 1.2.3 is too old"),
            ("", ""),
            (" \n ", ""),
        ] {
            assert_eq!(first_sentence(text), sentence);
        }
        let long = first_sentence(&"é".repeat(400));
        assert_eq!(long.chars().count(), 300);
        assert!(long.ends_with("é…"));
        assert_eq!(first_sentence(&"é".repeat(300)), "é".repeat(300));
    }

    #[test]
    fn a_huge_text_does_not_hold_up_the_bridge() {
        for text in ["(", "'/", "\u{1b}[", "/a", " "] {
            let sentence = first_sentence(&text.repeat(8 * 1024 * 1024));
            assert!(sentence.chars().count() <= 300);
        }
    }

    #[test]
    fn the_error_counts_and_not_where_it_happened() {
        for (stderr, sentence) in [
            (
                "node:internal/modules/cjs/loader:1433\n  throw err;\n  ^\n\n\
                 Error: Cannot find module '/home/ann/adapter.mjs'\n    at resolve (node:1:2)\n",
                "Error: Cannot find module '…'",
            ),
            (
                "file:///home/ann/a.mjs:1\nthrow new TypeError(\"boom\");\n      ^\n\nTypeError: boom\n",
                "TypeError: boom",
            ),
            (
                "error: unexpected argument '--acp' found\n\nUsage: agent\n",
                "error: unexpected argument '--acp' found",
            ),
            ("Killed\n", "Killed"),
            ("", ""),
        ] {
            assert_eq!(last_words(stderr), sentence);
        }
    }

    #[test]
    fn colour_codes_are_left_out() {
        let text = "\u{1b}[2m2026-01-01\u{1b}[0m \u{1b}[31mERROR\u{1b}[0m disk\tis full\r\n";
        assert_eq!(first_sentence(text), "2026-01-01 ERROR disk is full");
        assert_eq!(first_sentence("\u{1b}[31"), "");
        assert_eq!(first_sentence("\u{1b}"), "");
    }

    #[test]
    fn paths_are_left_out_and_addresses_stay() {
        for (text, sentence) in [
            ("cannot open /home/ann/notes.txt", "cannot open …"),
            ("cannot open '/home/ann/notes.txt'!", "cannot open '…'!"),
            (
                "cannot open \"/Users/ann/My notes/a, b.txt\", which is new",
                "cannot open \"…\", which is new",
            ),
            (
                r"cannot copy 'C:\Users\Ann Bee\a' to `/home/ann`",
                "cannot copy '…' to `…`",
            ),
            ("it's in /home/ann/notes", "it's in …"),
            ("at run (/Users/ann/app.js:12:3)", "at run (…)"),
            ("cwd=/Users/ann/app, mode=plan", "cwd=…, mode=plan"),
            (r"cannot open C:\Users\ann\notes.txt.", "cannot open …."),
            (r"cannot open \\server\ann", "cannot open …"),
            ("cannot open ~/notes.txt: denied", "cannot open …: denied"),
            ("cannot open file:///home/ann/x", "cannot open …"),
            ("see https://example.com/a/b", "see https://example.com/a/b"),
            ("unknown command /review", "unknown command /review"),
            ("read and/or write", "read and/or write"),
        ] {
            assert_eq!(first_sentence(text), sentence);
        }
    }
}
