//! A small EDN reader for Jepsen histories.
//!
//! Supported: maps, vectors, lists, keywords, symbols, integers (optional
//! sign, optional `N` suffix), other numbers (kept as text), `nil`,
//! booleans, strings with escapes, `;` comments and commas as whitespace.
//! Rejected with an error: `#` dispatch forms (sets, tagged literals,
//! discard) and character literals. Collections are parsed with an
//! explicit stack, so input cannot drive recursion.

use super::ElleError;
use super::lex;

/// An EDN value.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Edn {
    Nil,
    Bool(bool),
    Int(i128),
    /// A non-integer number, kept as its source text.
    Num(String),
    Str(String),
    /// Keyword without the leading colon.
    Kw(String),
    Sym(String),
    Vec(Vec<Edn>),
    List(Vec<Edn>),
    Map(Vec<(Edn, Edn)>),
}

impl Edn {
    /// The elements of a vector or list.
    pub(crate) fn seq(&self) -> Option<&[Edn]> {
        match self {
            Edn::Vec(v) | Edn::List(v) => Some(v),
            _ => None,
        }
    }

    /// The text of a keyword, string or symbol.
    pub(crate) fn name(&self) -> Option<&str> {
        match self {
            Edn::Kw(s) | Edn::Str(s) | Edn::Sym(s) => Some(s),
            _ => None,
        }
    }

    /// Map lookup by keyword or string key.
    pub(crate) fn get(&self, key: &str) -> Option<&Edn> {
        let Edn::Map(pairs) = self else {
            return None;
        };
        pairs
            .iter()
            .find(|(k, _)| matches!(k, Edn::Kw(s) | Edn::Str(s) if s == key))
            .map(|(_, v)| v)
    }
}

/// Size bounds for one parse.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Bounds {
    /// Maximum collection nesting.
    pub(crate) depth: usize,
    /// Maximum elements of a nested collection (map entries count once).
    pub(crate) list: usize,
    /// Maximum top-level forms, and elements of a top-level vector or list.
    pub(crate) top: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Vec,
    List,
    Map,
}

struct Frame {
    kind: Kind,
    items: Vec<Edn>,
}

impl Frame {
    fn finish(self, lx: &lex::Lexer) -> Result<Edn, ElleError> {
        match self.kind {
            Kind::Vec => Ok(Edn::Vec(self.items)),
            Kind::List => Ok(Edn::List(self.items)),
            Kind::Map => {
                if !self.items.len().is_multiple_of(2) {
                    return Err(ElleError::Syntax {
                        line: lx.line(),
                        msg: "map with an odd number of forms".into(),
                    });
                }
                let mut pairs = Vec::with_capacity(self.items.len() / 2);
                let mut it = self.items.into_iter();
                while let (Some(k), Some(v)) = (it.next(), it.next()) {
                    pairs.push((k, v));
                }
                Ok(Edn::Map(pairs))
            }
        }
    }
}

/// Parses every top-level form of `src`.
#[cfg(test)]
pub(crate) fn parse_all(src: &str, b: Bounds) -> Result<Vec<Edn>, ElleError> {
    parse_located(src, b).map(|(forms, _)| forms)
}

/// Byte offsets where forms start, for error messages: of every top-level
/// form, and of every element of top-level vectors and lists (the
/// operations when one vector wraps the whole history).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Starts {
    pub(crate) top: Vec<usize>,
    pub(crate) inner: Vec<usize>,
}

/// Parses every top-level form of `src`, with where each starts.
pub(crate) fn parse_located(src: &str, b: Bounds) -> Result<(Vec<Edn>, Starts), ElleError> {
    let mut lx = lex::Lexer::new(src);
    let mut stack: Vec<Frame> = Vec::new();
    let mut top = Vec::new();
    let mut starts = Starts::default();
    while let Some(c) = lx.skip_ws() {
        if !matches!(c, b']' | b')' | b'}') {
            match stack.as_slice() {
                [] => starts.top.push(lx.pos()),
                [f] if !matches!(f.kind, Kind::Map) => starts.inner.push(lx.pos()),
                _ => {}
            }
        }
        let value = match c {
            b'[' | b'(' | b'{' => {
                if stack.len() >= b.depth {
                    return Err(ElleError::Limit {
                        what: "nesting depth",
                    });
                }
                lx.bump();
                let kind = match c {
                    b'[' => Kind::Vec,
                    b'(' => Kind::List,
                    _ => Kind::Map,
                };
                stack.push(Frame {
                    kind,
                    items: Vec::new(),
                });
                continue;
            }
            b']' | b')' | b'}' => {
                lx.bump();
                close(&mut stack, c, &lx)?
            }
            _ => lx.atom()?,
        };
        push_value(&mut stack, &mut top, value, b)?;
    }
    if !stack.is_empty() {
        return Err(ElleError::Syntax {
            line: lx.line(),
            msg: "unexpected end of input inside a collection".into(),
        });
    }
    Ok((top, starts))
}

fn close(stack: &mut Vec<Frame>, c: u8, lx: &lex::Lexer) -> Result<Edn, ElleError> {
    let want = match c {
        b']' => Kind::Vec,
        b')' => Kind::List,
        _ => Kind::Map,
    };
    match stack.pop() {
        Some(f) if f.kind == want => f.finish(lx),
        _ => Err(ElleError::Syntax {
            line: lx.line(),
            msg: format!("unmatched '{}'", char::from(c)),
        }),
    }
}

fn push_value(
    stack: &mut [Frame],
    top: &mut Vec<Edn>,
    value: Edn,
    b: Bounds,
) -> Result<(), ElleError> {
    let depth = stack.len();
    let (items, cap) = match stack.last_mut() {
        None => (top, b.top),
        Some(f) => {
            // A top-level vector or list wraps the whole history.
            let cap = match f.kind {
                Kind::Map => b.list.saturating_mul(2),
                _ if depth == 1 => b.top,
                _ => b.list,
            };
            (&mut f.items, cap)
        }
    };
    if items.len() >= cap {
        return Err(ElleError::Limit {
            what: "list length",
        });
    }
    items.push(value);
    Ok(())
}

/// Writes `v` as EDN text. Nesting below `depth` levels is elided as
/// `...`, which bounds the recursion.
pub(crate) fn print(v: &Edn, depth: usize, out: &mut String) {
    match v {
        Edn::Nil => out.push_str("nil"),
        Edn::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Edn::Int(i) => out.push_str(&i.to_string()),
        Edn::Num(s) | Edn::Sym(s) => out.push_str(s),
        Edn::Str(s) => lex::quote(s, out),
        Edn::Kw(s) => {
            out.push(':');
            out.push_str(s);
        }
        Edn::Vec(_) | Edn::List(_) | Edn::Map(_) if depth == 0 => out.push_str("..."),
        Edn::Vec(xs) => print_seq(xs, "[", "]", depth, out),
        Edn::List(xs) => print_seq(xs, "(", ")", depth, out),
        Edn::Map(pairs) => {
            out.push('{');
            for (i, (k, val)) in pairs.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                print(k, depth.saturating_sub(1), out);
                out.push(' ');
                print(val, depth.saturating_sub(1), out);
            }
            out.push('}');
        }
    }
}

fn print_seq(xs: &[Edn], open: &str, close: &str, depth: usize, out: &mut String) {
    out.push_str(open);
    for (i, x) in xs.iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        print(x, depth.saturating_sub(1), out);
    }
    out.push_str(close);
}

#[cfg(test)]
mod tests {
    use super::*;

    const B: Bounds = Bounds {
        depth: 8,
        list: 8,
        top: 8,
    };

    fn one(src: &str) -> Edn {
        let mut v = parse_all(src, B).unwrap();
        assert_eq!(v.len(), 1, "{src}");
        v.remove(0)
    }

    #[test]
    fn parses_forms() {
        let v = one(r#"{:a 1, :b [nil true false "x\"\n\u0041"] :c (sym -2 +3 7N 1.5)} ; c"#);
        assert_eq!(v.get("a"), Some(&Edn::Int(1)));
        assert_eq!(
            v.get("b"),
            Some(&Edn::Vec(vec![
                Edn::Nil,
                Edn::Bool(true),
                Edn::Bool(false),
                Edn::Str("x\"\nA".into())
            ]))
        );
        let c = v.get("c").unwrap().seq().unwrap();
        assert_eq!(c[0], Edn::Sym("sym".into()));
        assert_eq!(c[1..4], [Edn::Int(-2), Edn::Int(3), Edn::Int(7)]);
        assert_eq!(c[4], Edn::Num("1.5".into()));
        assert_eq!(v.get("zz"), None);
        assert_eq!(Edn::Nil.get("a"), None);
        assert_eq!(Edn::Nil.name(), None);
        assert_eq!(parse_all(" ;only\n, ", B).unwrap(), []);
    }

    #[test]
    fn rejects_bad_input() {
        for bad in [
            "{:a}",
            "[1",
            "]",
            "(]",
            "#{1}",
            "\\a",
            "\"abc",
            ":",
            "\"\\q\"",
            "99999999999999999999999999999999999999999",
        ] {
            assert!(parse_all(bad, B).is_err(), "{bad}");
        }
        let deep = "[".repeat(9);
        assert_eq!(
            parse_all(&deep, B),
            Err(ElleError::Limit {
                what: "nesting depth"
            })
        );
        assert!(parse_all("[[1 2 3 4 5 6 7 8 9]]", B).is_err());
        assert!(parse_all("[1 2 3 4 5 6 7 8 9]", B).is_err());
        assert!(parse_all("1 2 3 4 5 6 7 8 9", B).is_err());
        assert!(parse_all("{:a 1 :b 2 :c 3 :d 4 :e 5}", B).is_ok());
        match parse_all("\n\n[1", B) {
            Err(ElleError::Syntax { line, .. }) => assert_eq!(line, 3),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn prints_values() {
        let v = one(r#"{:a [1 (x "q\"")], :b nil, :c true, :d 1.5}"#);
        let mut s = String::new();
        print(&v, 8, &mut s);
        assert_eq!(s, r#"{:a [1 (x "q\"")], :b nil, :c true, :d 1.5}"#);
        let mut s = String::new();
        print(&v, 1, &mut s);
        assert_eq!(s, "{:a ..., :b nil, :c true, :d 1.5}");
        let mut s = String::new();
        print(&Edn::Bool(false), 0, &mut s);
        assert_eq!(s, "false");
    }
}
