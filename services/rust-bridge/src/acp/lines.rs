//! The lines of what an agent writes, up to a length that the bridge can hold.

use std::io;
use tokio::io::{AsyncBufRead, AsyncBufReadExt};

#[derive(Debug, PartialEq)]
pub(super) enum Line {
    /// Without the line break.
    Text(Vec<u8>),
    TooLong,
}

/// The next line, or `None` at the end.
pub(super) async fn next_line(
    input: &mut (impl AsyncBufRead + Unpin),
    limit: usize,
) -> io::Result<Option<Line>> {
    let mut line = Line::Text(Vec::new());
    loop {
        let data = input.fill_buf().await?;
        let at_end = data.is_empty();
        let line_break = data.iter().position(|byte| *byte == b'\n');
        let part = &data[..line_break.unwrap_or(data.len())];
        if let Line::Text(text) = &mut line {
            if text.len() + part.len() <= limit {
                text.extend_from_slice(part);
            } else {
                line = Line::TooLong;
            }
        }
        let used = part.len() + usize::from(line_break.is_some());
        input.consume(used);

        if at_end && line == Line::Text(Vec::new()) {
            return Ok(None);
        }
        if at_end || line_break.is_some() {
            return Ok(Some(line));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::BufReader;

    #[tokio::test]
    async fn a_line_may_come_in_parts_and_must_not_be_too_long() {
        let text = |text: &str| Line::Text(text.into());
        for (input, expected) in [
            (
                "12345\n123456\n\n12\n",
                vec![text("12345"), Line::TooLong, text(""), text("12")],
            ),
            // The last line needs no line break.
            ("1\n2", vec![text("1"), text("2")]),
            ("1\n234567", vec![text("1"), Line::TooLong]),
            ("", vec![]),
        ] {
            for part in [1, 4, 100] {
                let mut input = BufReader::with_capacity(part, input.as_bytes());
                let mut lines = Vec::new();
                while let Some(line) = next_line(&mut input, 5).await.unwrap() {
                    lines.push(line);
                }
                assert_eq!(lines, expected);
            }
        }
    }
}
