//! elle-cli JSON input, deserialised straight into EDN values.
//!
//! There is no intermediate `serde_json::Value`: building one before the
//! limits were checked held two trees (and a `BTreeMap` per object) at
//! once, about 19 times the input at peak. A seed counts elements while
//! parsing, refuses a collection past `Bounds::list` or the whole input
//! past [`max_values`] as soon as it is reached, and stores each finished
//! collection without spare capacity.

use super::ElleError;
use super::edn::{Bounds, Edn, Starts};
use serde::de::{DeserializeSeed, MapAccess, SeqAccess, Visitor};
use std::cell::Cell;
use std::fmt;

/// Most values (scalars and collections) one input may hold. Every JSON
/// value takes at least two bytes with its separator, and real Elle
/// histories spend well over three, so a third of the input size only
/// refuses padding built to exhaust memory.
pub(crate) fn max_values(input_len: usize) -> usize {
    (input_len / 3).max(1024)
}

/// Why parsing stopped, kept beside serde's own error.
#[derive(Clone, Copy)]
enum Stop {
    Depth,
    List,
    Total,
}

struct Ctx {
    b: Bounds,
    left: Cell<usize>,
    stop: Cell<Option<Stop>>,
}

impl Ctx {
    fn fail<E: serde::de::Error>(&self, why: Stop) -> E {
        self.stop.set(Some(why));
        E::custom("limit")
    }

    fn take<E: serde::de::Error>(&self) -> Result<(), E> {
        match self.left.get().checked_sub(1) {
            Some(n) => {
                self.left.set(n);
                Ok(())
            }
            None => Err(self.fail(Stop::Total)),
        }
    }
}

/// Deserialises one value at nesting `depth` into an [`Edn`].
#[derive(Clone, Copy)]
struct Seed<'a> {
    ctx: &'a Ctx,
    depth: usize,
    /// Element cap of a collection read by this seed.
    cap: usize,
}

impl Seed<'_> {
    fn child(self) -> Self {
        Seed {
            ctx: self.ctx,
            depth: self.depth + 1,
            cap: self.ctx.b.list,
        }
    }

    fn open<E: serde::de::Error>(self) -> Result<(), E> {
        if self.depth > self.ctx.b.depth {
            return Err(self.ctx.fail(Stop::Depth));
        }
        Ok(())
    }
}

impl<'de> DeserializeSeed<'de> for Seed<'_> {
    type Value = Edn;

    fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<Edn, D::Error> {
        self.ctx.take()?;
        d.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Seed<'_> {
    type Value = Edn;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a JSON value")
    }

    fn visit_unit<E>(self) -> Result<Edn, E> {
        Ok(Edn::Nil)
    }

    fn visit_bool<E>(self, v: bool) -> Result<Edn, E> {
        Ok(Edn::Bool(v))
    }

    fn visit_i64<E>(self, v: i64) -> Result<Edn, E> {
        Ok(Edn::Int(i128::from(v)))
    }

    fn visit_u64<E>(self, v: u64) -> Result<Edn, E> {
        Ok(Edn::Int(i128::from(v)))
    }

    fn visit_f64<E: serde::de::Error>(self, v: f64) -> Result<Edn, E> {
        // The same text `serde_json::Number` would print.
        serde_json::Number::from_f64(v)
            .map(|n| Edn::Num(n.to_string()))
            .ok_or_else(|| E::custom("non-finite number"))
    }

    fn visit_str<E>(self, v: &str) -> Result<Edn, E> {
        Ok(Edn::Str(v.to_string()))
    }

    fn visit_string<E>(self, v: String) -> Result<Edn, E> {
        Ok(Edn::Str(v))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Edn, A::Error> {
        self.open()?;
        let mut items = Vec::new();
        while let Some(x) = seq.next_element_seed(self.child())? {
            if items.len() >= self.cap {
                return Err(self.ctx.fail(Stop::List));
            }
            items.push(x);
        }
        items.shrink_to_fit();
        Ok(Edn::Vec(items))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Edn, A::Error> {
        self.open()?;
        let mut pairs: Vec<(String, Edn)> = Vec::new();
        while let Some(k) = map.next_key::<String>()? {
            if pairs.len() >= self.cap {
                return Err(self.ctx.fail(Stop::List));
            }
            let v = map.next_value_seed(self.child())?;
            pairs.push((k, v));
        }
        Ok(Edn::Map(object(pairs)))
    }
}

/// Object entries in key order, the last of duplicate keys kept: what a
/// `serde_json::Map` held before.
fn object(mut pairs: Vec<(String, Edn)>) -> Vec<(Edn, Edn)> {
    pairs.reverse();
    pairs.sort_by(|a, b| a.0.cmp(&b.0));
    pairs.dedup_by(|later, kept| later.0 == kept.0);
    pairs.into_iter().map(|(k, v)| (Edn::Str(k), v)).collect()
}

/// Reads the top level: an array's elements become forms (up to
/// `Bounds::top`), any other value is one form.
struct Top<'a> {
    seed: Seed<'a>,
    out: &'a mut Vec<Edn>,
}

impl<'de> DeserializeSeed<'de> for Top<'_> {
    type Value = ();

    fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
        d.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Top<'_> {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a JSON value")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        let Top { seed, out } = self;
        let one = Seed { depth: 1, ..seed };
        while let Some(x) = seq.next_element_seed(one)? {
            push_top(out, x, seed.ctx)?;
        }
        Ok(())
    }

    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<(), A::Error> {
        let v = self.seed.visit_map(map)?;
        push_top(self.out, v, self.seed.ctx)
    }

    fn visit_unit<E: serde::de::Error>(self) -> Result<(), E> {
        push_top(self.out, Edn::Nil, self.seed.ctx)
    }

    fn visit_bool<E: serde::de::Error>(self, v: bool) -> Result<(), E> {
        push_top(self.out, Edn::Bool(v), self.seed.ctx)
    }

    fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<(), E> {
        push_top(self.out, Edn::Int(i128::from(v)), self.seed.ctx)
    }

    fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<(), E> {
        push_top(self.out, Edn::Int(i128::from(v)), self.seed.ctx)
    }

    fn visit_f64<E: serde::de::Error>(self, v: f64) -> Result<(), E> {
        let n = self.seed.visit_f64(v)?;
        push_top(self.out, n, self.seed.ctx)
    }

    fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<(), E> {
        push_top(self.out, Edn::Str(v.to_string()), self.seed.ctx)
    }
}

fn push_top<E: serde::de::Error>(out: &mut Vec<Edn>, v: Edn, ctx: &Ctx) -> Result<(), E> {
    if out.len() >= ctx.b.top {
        return Err(ctx.fail(Stop::List));
    }
    out.push(v);
    Ok(())
}

/// Parses a JSON array of operations or a stream of JSON values (JSONL).
/// Top-level arrays are flattened into the operation sequence.
#[cfg(test)]
pub(crate) fn parse_all(src: &str, b: Bounds) -> Result<Vec<Edn>, ElleError> {
    parse_located(src, b)
}

/// Every top-level value of `src`.
pub(crate) fn parse_located(src: &str, b: Bounds) -> Result<Vec<Edn>, ElleError> {
    if crate::io::depth_exceeds(src.as_bytes(), b.depth) {
        return Err(ElleError::Limit {
            what: "nesting depth",
        });
    }
    let ctx = Ctx {
        b,
        left: Cell::new(max_values(src.len())),
        stop: Cell::new(None),
    };
    let seed = Seed {
        ctx: &ctx,
        depth: 0,
        cap: b.list,
    };
    let mut out = Vec::new();
    let mut de = serde_json::Deserializer::from_str(src);
    // `end` succeeds once only whitespace is left; otherwise it leaves the
    // next value in place.
    while de.end().is_err() {
        let top = Top {
            seed,
            out: &mut out,
        };
        top.deserialize(&mut de).map_err(|e| match ctx.stop.get() {
            Some(Stop::Depth) => ElleError::Limit {
                what: "nesting depth",
            },
            Some(Stop::List) => ElleError::Limit {
                what: "list length",
            },
            Some(Stop::Total) => ElleError::Limit {
                what: "value count",
            },
            None => ElleError::Syntax {
                line: e.line() as u64,
                msg: e.to_string(),
            },
        })?;
    }
    out.shrink_to_fit();
    Ok(out)
}

/// Where the forms [`parse_located`] returns start in well-formed JSON
/// `src`: each top-level value, or each element of a top-level array (the
/// parser flattens those). A plain scan, run only to put a line in an
/// error message.
pub(crate) fn starts(src: &str) -> Starts {
    let mut st = Starts::default();
    let (mut depth, mut in_str, mut esc, mut in_elem) = (0usize, false, false, false);
    let mut top_array = false;
    for (i, &c) in src.as_bytes().iter().enumerate() {
        if in_str {
            match (esc, c) {
                (true, _) => esc = false,
                (false, b'\\') => esc = true,
                (false, b'"') => in_str = false,
                _ => {}
            }
            continue;
        }
        if c.is_ascii_whitespace() {
            continue;
        }
        let closing = matches!(c, b']' | b'}');
        if depth == 0 && !closing {
            top_array = c == b'[';
            in_elem = false;
            if !top_array {
                st.top.push(i);
            }
        } else if depth == 1 && top_array && !in_elem && !closing && c != b',' {
            st.top.push(i);
            in_elem = true;
        }
        match c {
            b'"' => in_str = true,
            b'[' | b'{' => depth += 1,
            b']' | b'}' => depth = depth.saturating_sub(1),
            b',' if depth == 1 => in_elem = false,
            _ => {}
        }
    }
    st
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(list: usize, top: usize) -> Bounds {
        Bounds {
            depth: 4,
            list,
            top,
        }
    }

    #[test]
    fn values_and_objects() {
        let v = parse_all(r#"{"b":1,"a":[true,null,-2,1.5,"s"],"b":2} 7"#, b(10, 10)).unwrap();
        assert_eq!(
            v,
            vec![
                Edn::Map(vec![
                    (
                        Edn::Str("a".into()),
                        Edn::Vec(vec![
                            Edn::Bool(true),
                            Edn::Nil,
                            Edn::Int(-2),
                            Edn::Num("1.5".into()),
                            Edn::Str("s".into()),
                        ])
                    ),
                    (Edn::Str("b".into()), Edn::Int(2)),
                ]),
                Edn::Int(7),
            ]
        );
        assert_eq!(
            parse_all(
                "[1, 2] [3] \"x\" false null 18446744073709551615 0.25",
                b(10, 10)
            )
            .unwrap(),
            vec![
                Edn::Int(1),
                Edn::Int(2),
                Edn::Int(3),
                Edn::Str("x".into()),
                Edn::Bool(false),
                Edn::Nil,
                Edn::Int(i128::from(u64::MAX)),
                Edn::Num("0.25".into()),
            ]
        );
        assert_eq!(parse_all("  \n ", b(1, 1)).unwrap(), vec![]);
        assert!(matches!(
            parse_all("[1,", b(10, 10)),
            Err(ElleError::Syntax { .. })
        ));
        assert!(matches!(
            parse_all("1e999", b(10, 10)),
            Err(ElleError::Syntax { .. })
        ));
    }

    #[test]
    fn limits_stop_early() {
        let list = Err(ElleError::Limit {
            what: "list length",
        });
        assert_eq!(parse_all("[[1,2,3]]", b(2, 10)), list);
        assert_eq!(parse_all(r#"{"a":1,"b":2,"c":3}"#, b(2, 10)), list);
        assert_eq!(parse_all("[1,2,3]", b(10, 2)), list);
        assert_eq!(parse_all("1 2 3", b(10, 2)), list);
        assert_eq!(
            parse_all("[[[[[[1]]]]]]", b(100, 100)),
            Err(ElleError::Limit {
                what: "nesting depth"
            })
        );
        // Padding that is all tiny values runs out of the value budget.
        let pad = format!("[{}0]", "0,".repeat(3000));
        let wide = Bounds {
            depth: 4,
            list: 1 << 20,
            top: 1 << 20,
        };
        assert_eq!(
            parse_all(&pad, wide),
            Err(ElleError::Limit {
                what: "value count"
            })
        );
        assert_eq!(max_values(9000), 3000);
        assert_eq!(max_values(10), 1024);
    }
}
