//! Reading newline-delimited messages no longer than a set size, so a peer
//! that never ends a line cannot make the host hold all it sends.

use std::io;

use tokio::io::{AsyncBufRead, AsyncBufReadExt};

/// What one line read as.
#[derive(Debug, PartialEq, Eq)]
pub enum Line {
    /// The line, without its newline.
    Whole(Vec<u8>),
    /// A line longer than the most a line may be, told as soon as it is;
    /// what it held is gone, and the rest of it is skipped on the next read.
    TooLong,
}

/// The lines of `from`, each of at most `max` bytes.
pub struct Lines<R> {
    from: R,
    max: usize,
    /// In a line already told as too long.
    skipping: bool,
}

impl<R: AsyncBufRead + Unpin> Lines<R> {
    pub fn new(from: R, max: usize) -> Self {
        Self {
            from,
            max,
            skipping: false,
        }
    }

    /// The next line, or `None` at the end. A last line with no newline is
    /// a line all the same.
    pub async fn next(&mut self) -> io::Result<Option<Line>> {
        let mut line = Vec::new();
        loop {
            let available = self.from.fill_buf().await?;
            if available.is_empty() {
                self.skipping = false;
                return Ok((!line.is_empty()).then_some(Line::Whole(line)));
            }
            let (taken, ended) = match available.iter().position(|&b| b == b'\n') {
                Some(at) => (at, true),
                None => (available.len(), false),
            };
            if self.skipping {
                self.from.consume(taken + usize::from(ended));
                self.skipping = !ended;
                continue;
            }
            if line.len() + taken > self.max {
                self.from.consume(taken + usize::from(ended));
                self.skipping = !ended;
                return Ok(Some(Line::TooLong));
            }
            line.extend_from_slice(&available[..taken]);
            self.from.consume(taken + usize::from(ended));
            if ended {
                return Ok(Some(Line::Whole(line)));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::BufReader;

    use super::*;

    async fn read_all(input: &[u8], max: usize, buffer: usize) -> Vec<Line> {
        let mut lines = Lines::new(BufReader::with_capacity(buffer, input), max);
        let mut read = Vec::new();
        while let Some(line) = lines.next().await.unwrap() {
            read.push(line);
        }
        read
    }

    fn whole(line: &str) -> Line {
        Line::Whole(line.as_bytes().to_vec())
    }

    #[tokio::test]
    async fn lines_are_read_without_their_newlines_and_a_last_one_with_none_counts() {
        assert_eq!(
            read_all(b"one\n\ntwo\nthree", 8, 2).await,
            vec![whole("one"), whole(""), whole("two"), whole("three")]
        );
    }

    #[tokio::test]
    async fn a_line_of_exactly_the_most_is_read_and_a_longer_one_is_told_and_skipped() {
        assert_eq!(
            read_all(b"abcd\nabcde\nok\n", 4, 3).await,
            vec![whole("abcd"), Line::TooLong, whole("ok")]
        );
    }

    #[tokio::test]
    async fn a_last_line_too_long_with_no_newline_is_told() {
        assert_eq!(
            read_all(b"ok\nabcdef", 4, 2).await,
            vec![whole("ok"), Line::TooLong]
        );
    }
}
