//! Bounded physical line reader over a `BufRead`.

use super::{Limits, ParseError};
use std::io::{BufRead, ErrorKind};

/// Reads lines without ever buffering more than `max_line` bytes of one
/// line, and counts total bytes against `max_bytes`.
pub(super) struct LineReader<R> {
    inner: R,
    line: u64,
    total: u64,
    max_line: usize,
    max_bytes: u64,
    done: bool,
}

impl<R: BufRead> LineReader<R> {
    pub(super) fn new(inner: R, limits: &Limits) -> Self {
        LineReader {
            inner,
            line: 0,
            total: 0,
            max_line: limits.max_line,
            max_bytes: limits.max_bytes,
            done: false,
        }
    }

    /// Reads the next line into `buf` (without the newline and a trailing
    /// carriage return) and returns its 1-based number, or `None` at end of
    /// input.
    pub(super) fn next_line(&mut self, buf: &mut Vec<u8>) -> Result<Option<u64>, ParseError> {
        buf.clear();
        if self.done {
            return Ok(None);
        }
        let line = self.line.saturating_add(1);
        let mut saw_any = false;
        loop {
            let avail = match self.inner.fill_buf() {
                Ok(b) => b,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => {
                    return Err(ParseError::Io {
                        line,
                        msg: e.to_string(),
                    });
                }
            };
            if avail.is_empty() {
                self.done = true;
                if !saw_any {
                    return Ok(None);
                }
                break;
            }
            saw_any = true;
            let newline = avail.iter().position(|&b| b == b'\n');
            let (take, content) = match newline {
                Some(p) => (p.saturating_add(1), p),
                None => (avail.len(), avail.len()),
            };
            self.total = self.total.saturating_add(take as u64);
            if self.total > self.max_bytes {
                return Err(ParseError::Limit {
                    line,
                    what: "file size",
                });
            }
            if buf.len().saturating_add(content) > self.max_line {
                return Err(ParseError::Limit {
                    line,
                    what: "line length",
                });
            }
            buf.extend_from_slice(avail.get(..content).unwrap_or_default());
            self.inner.consume(take);
            if newline.is_some() {
                break;
            }
        }
        self.line = line;
        if buf.last() == Some(&b'\r') {
            buf.pop();
        }
        Ok(Some(line))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufReader, Read};

    fn limits(max_line: usize, max_bytes: u64) -> Limits {
        Limits {
            max_bytes,
            max_line,
            ..Limits::default()
        }
    }

    #[test]
    fn splits_lines_across_small_buffers() {
        let data = b"ab\r\n\ncdef\nxyz";
        let r = BufReader::with_capacity(2, &data[..]);
        let mut lr = LineReader::new(r, &limits(10, 100));
        let mut buf = Vec::new();
        let mut got = Vec::new();
        while let Some(n) = lr.next_line(&mut buf).unwrap() {
            got.push((n, String::from_utf8(buf.clone()).unwrap()));
        }
        assert_eq!(
            got,
            [
                (1, "ab".to_string()),
                (2, String::new()),
                (3, "cdef".to_string()),
                (4, "xyz".to_string())
            ]
        );
        assert_eq!(lr.next_line(&mut buf).unwrap(), None);
    }

    #[test]
    fn long_line_rejected_without_full_buffering() {
        // An endless reader: the line never ends, but reading stops.
        let r = BufReader::with_capacity(8, std::io::repeat(b'a'));
        let mut lr = LineReader::new(r, &limits(16, u64::MAX));
        let mut buf = Vec::new();
        assert_eq!(
            lr.next_line(&mut buf),
            Err(ParseError::Limit {
                line: 1,
                what: "line length"
            })
        );
        assert!(buf.len() <= 16);
    }

    #[test]
    fn total_bytes_limit_reports_line() {
        let data = b"aaaa\nbbbb\ncccc\n";
        let mut lr = LineReader::new(&data[..], &limits(100, 8));
        let mut buf = Vec::new();
        assert_eq!(lr.next_line(&mut buf), Ok(Some(1)));
        assert_eq!(
            lr.next_line(&mut buf),
            Err(ParseError::Limit {
                line: 2,
                what: "file size"
            })
        );
    }

    struct Failing {
        interrupted: bool,
    }

    impl Read for Failing {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            if self.interrupted {
                self.interrupted = false;
                return Err(std::io::Error::from(ErrorKind::Interrupted));
            }
            Err(std::io::Error::other("boom"))
        }
    }

    #[test]
    fn io_errors_are_reported() {
        let r = BufReader::new(Failing { interrupted: true });
        let mut lr = LineReader::new(r, &limits(10, 10));
        let mut buf = Vec::new();
        assert!(matches!(
            lr.next_line(&mut buf),
            Err(ParseError::Io { line: 1, .. })
        ));
    }
}
