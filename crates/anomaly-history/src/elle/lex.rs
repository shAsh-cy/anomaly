//! Tokens of the EDN subset: whitespace, strings, keywords and atoms.

use super::ElleError;
use super::edn::Edn;
use std::fmt::Write as _;

pub(crate) struct Lexer<'a> {
    src: &'a str,
    pos: usize,
}

fn is_delim(b: u8) -> bool {
    b.is_ascii_whitespace()
        || matches!(
            b,
            b',' | b';' | b'"' | b'[' | b']' | b'(' | b')' | b'{' | b'}'
        )
}

impl<'a> Lexer<'a> {
    pub(crate) fn new(src: &'a str) -> Self {
        Lexer { src, pos: 0 }
    }

    fn bytes(&self) -> &'a [u8] {
        self.src.as_bytes()
    }

    /// Byte offset of the current position.
    pub(crate) fn pos(&self) -> usize {
        self.pos
    }

    /// 1-based line of the current position. Linear in the input; used
    /// only for error messages.
    pub(crate) fn line(&self) -> u64 {
        let before = self.bytes().get(..self.pos).unwrap_or_default();
        before.split(|&b| b == b'\n').count() as u64
    }

    fn err(&self, msg: impl Into<String>) -> ElleError {
        ElleError::Syntax {
            line: self.line(),
            msg: msg.into(),
        }
    }

    /// Skips whitespace, commas and comments; returns the next byte.
    pub(crate) fn skip_ws(&mut self) -> Option<u8> {
        loop {
            let b = *self.bytes().get(self.pos)?;
            if b == b';' {
                while let Some(&c) = self.bytes().get(self.pos) {
                    if c == b'\n' {
                        break;
                    }
                    self.pos += 1;
                }
            } else if b.is_ascii_whitespace() || b == b',' {
                self.pos += 1;
            } else {
                return Some(b);
            }
        }
    }

    /// Advances past one ASCII byte.
    pub(crate) fn bump(&mut self) {
        self.pos = self.pos.saturating_add(1);
    }

    /// Reads a string, keyword or other atom at the current position.
    pub(crate) fn atom(&mut self) -> Result<Edn, ElleError> {
        match self.bytes().get(self.pos) {
            Some(b'"') => self.string().map(Edn::Str),
            Some(b'#') => Err(self.err("'#' forms (sets, tags, discard) are not supported")),
            Some(b'\\') => Err(self.err("character literals are not supported")),
            Some(b':') => {
                self.bump();
                let tok = self.token();
                if tok.is_empty() {
                    return Err(self.err("empty keyword"));
                }
                Ok(Edn::Kw(tok.to_string()))
            }
            _ => {
                let tok = self.token();
                self.classify(tok)
            }
        }
    }

    fn token(&mut self) -> &'a str {
        let start = self.pos;
        while let Some(&b) = self.bytes().get(self.pos) {
            if is_delim(b) {
                break;
            }
            self.pos += 1;
        }
        // Delimiters are ASCII, so both ends are char boundaries.
        self.src.get(start..self.pos).unwrap_or_default()
    }

    fn classify(&self, tok: &str) -> Result<Edn, ElleError> {
        match tok {
            "nil" => return Ok(Edn::Nil),
            "true" => return Ok(Edn::Bool(true)),
            "false" => return Ok(Edn::Bool(false)),
            _ => {}
        }
        let unsigned = tok.strip_prefix(['+', '-']).unwrap_or(tok);
        if !unsigned.starts_with(|c: char| c.is_ascii_digit()) {
            return Ok(Edn::Sym(tok.to_string()));
        }
        let int = tok.strip_suffix('N').unwrap_or(tok);
        let int = int.strip_prefix('+').unwrap_or(int);
        let digits = int.strip_prefix('-').unwrap_or(int);
        if digits.bytes().all(|b| b.is_ascii_digit()) {
            return int
                .parse::<i128>()
                .map(Edn::Int)
                .map_err(|_| self.err(format!("integer out of range: {tok}")));
        }
        Ok(Edn::Num(tok.to_string()))
    }

    fn string(&mut self) -> Result<String, ElleError> {
        self.bump();
        let mut out = String::new();
        let rest = self.src.get(self.pos..).unwrap_or_default();
        let mut chars = rest.char_indices();
        while let Some((i, c)) = chars.next() {
            match c {
                '"' => {
                    self.pos += i + 1;
                    return Ok(out);
                }
                '\\' => {
                    let Some((_, e)) = chars.next() else { break };
                    let decoded = match e {
                        'n' => '\n',
                        't' => '\t',
                        'r' => '\r',
                        'b' => '\u{8}',
                        'f' => '\u{c}',
                        '"' | '\\' | '/' => e,
                        'u' => {
                            let hex: String = chars.by_ref().take(4).map(|(_, h)| h).collect();
                            u32::from_str_radix(&hex, 16)
                                .ok()
                                .filter(|_| hex.len() == 4)
                                .and_then(char::from_u32)
                                .ok_or_else(|| self.err("bad \\u escape"))?
                        }
                        _ => return Err(self.err(format!("unknown escape \\{e}"))),
                    };
                    out.push(decoded);
                }
                _ => out.push(c),
            }
        }
        self.pos = self.src.len();
        Err(self.err("unterminated string"))
    }
}

/// Writes `s` as an EDN string literal.
pub(crate) fn quote(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if u32::from(c) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quote_round_trips_through_lexer() {
        let s = "a\"b\\c\nd\te\rf\u{1}g\u{e9}";
        let mut q = String::new();
        quote(s, &mut q);
        let mut lx = Lexer::new(&q);
        assert_eq!(lx.atom().unwrap(), Edn::Str(s.into()));
    }

    #[test]
    fn atoms() {
        let cases = [
            ("-", Edn::Sym("-".into())),
            ("+x", Edn::Sym("+x".into())),
            ("-12N", Edn::Int(-12)),
            ("+5", Edn::Int(5)),
            ("1e5", Edn::Num("1e5".into())),
            (":a/b", Edn::Kw("a/b".into())),
            ("\"\\b\\f\\/\"", Edn::Str("\u{8}\u{c}/".into())),
        ];
        for (src, want) in cases {
            assert_eq!(Lexer::new(src).atom().unwrap(), want, "{src}");
        }
        for bad in ["\"\\u12\"", "\"\\uZZZZ\"", "\"\\ud800\"", "\"abc\\"] {
            assert!(Lexer::new(bad).atom().is_err(), "{bad}");
        }
    }
}
