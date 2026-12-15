use super::*;

const HEADER: &str = r#"{"v":2,"workload":"d","tables":["t"],"indexed":[],"target":"x","seed":1}"#;
const OP: &str = r#"{"index":0,"process":0,"session":0,"type":"invoke","time":1,"txn":[{"f":"ap","tbl":0,"id":1,"tok":5}]}"#;

fn doc(lines: &[&str]) -> String {
    let mut s = String::new();
    for l in lines {
        s.push_str(l);
        s.push('\n');
    }
    s
}

fn err(text: &str, limits: &Limits) -> ParseError {
    read_history(text, limits).unwrap_err()
}

#[test]
fn round_trip_and_errors() {
    let text = doc(&[HEADER, OP]);
    let h = read_history(&text, &Limits::default()).unwrap();
    assert_eq!(h.ops.len(), 1);
    assert_eq!(write_history(&h), text);
    assert_eq!(err("", &Limits::default()), ParseError::MissingHeader);
    assert_eq!(err("\n  \n", &Limits::default()), ParseError::MissingHeader);
    let bad = doc(&[HEADER, "{nope"]);
    assert!(matches!(
        err(&bad, &Limits::default()),
        ParseError::Malformed { line: 2, .. }
    ));
    let tiny = Limits {
        max_bytes: 3,
        ..Limits::default()
    };
    assert_eq!(
        err(&text, &tiny),
        ParseError::Limit {
            line: 1,
            what: "file size"
        }
    );
    let short = Limits {
        max_line: HEADER.len(),
        ..Limits::default()
    };
    assert_eq!(
        err(&text, &short),
        ParseError::Limit {
            line: 2,
            what: "line length"
        }
    );
    assert!(read_history("{}", &Limits::default()).is_err());
}

#[test]
fn physical_line_numbers_count_blank_lines() {
    let text = doc(&["", HEADER, "", "  ", OP, "", "[1"]);
    assert!(matches!(
        err(&text, &Limits::default()),
        ParseError::Malformed { line: 7, .. }
    ));
    let text = doc(&["", HEADER, OP]);
    assert_eq!(
        read_history(&text, &Limits::default()).unwrap().ops.len(),
        1
    );
    let crlf = format!("{HEADER}\r\n{OP}\r\n");
    assert_eq!(
        read_history(&crlf, &Limits::default()).unwrap().ops.len(),
        1
    );
}

#[test]
fn file_size_limit_names_crossing_line() {
    let text = doc(&[HEADER, OP, OP]);
    let limits = Limits {
        max_bytes: (HEADER.len() + OP.len() + 3) as u64,
        ..Limits::default()
    };
    assert_eq!(
        err(&text, &limits),
        ParseError::Limit {
            line: 3,
            what: "file size"
        }
    );
}

#[test]
fn header_version_checked() {
    // Version 1 (table-wide weights, ADR 0013) and unknown versions.
    for v in ["\"v\":1", "\"v\":3"] {
        let h = HEADER.replace("\"v\":2", v);
        let text = doc(&[&h, OP]);
        let e = err(&text, &Limits::default());
        assert!(matches!(e, ParseError::Malformed { line: 1, .. }), "{e}");
    }
}

#[test]
fn version_two_bounds_weights_and_needs_grp_on_aggregates() {
    let op = |mop: &str| {
        format!(r#"{{"index":0,"process":0,"session":0,"type":"invoke","time":1,"txn":[{mop}]}}"#)
    };
    let ok = [
        r#"{"f":"ins","tbl":0,"id":1,"tok":1,"attr":0,"wbit":62,"grp":3}"#,
        r#"{"f":"agg","tbl":0,"pred":{"lo":1,"grp":3},"func":"sum","out":null}"#,
    ];
    for m in ok {
        let text = doc(&[HEADER, &op(m)]);
        assert!(read_history(&text, &Limits::default()).is_ok(), "{m}");
    }
    let bad = [
        r#"{"f":"ins","tbl":0,"id":1,"tok":1,"attr":0,"wbit":63,"grp":0}"#,
        r#"{"f":"ups","tbl":0,"id":1,"tok":1,"attr":0,"wbit":99,"grp":0,"out":null}"#,
        r#"{"f":"agg","tbl":0,"pred":{"lo":1},"func":"count","out":null}"#,
    ];
    for m in bad {
        let text = doc(&[HEADER, &op(m)]);
        let e = err(&text, &Limits::default());
        assert!(
            matches!(e, ParseError::Malformed { line: 2, .. }),
            "{m}: {e}"
        );
    }
}

#[test]
fn op_count_limit() {
    let text = doc(&[HEADER, OP, OP, OP]);
    let limits = Limits {
        max_ops: 2,
        ..Limits::default()
    };
    assert_eq!(
        err(&text, &limits),
        ParseError::Limit {
            line: 4,
            what: "operation count"
        }
    );
}

#[test]
fn mop_count_limit() {
    let op = r#"{"index":0,"process":0,"session":0,"type":"invoke","time":1,"txn":[{"f":"ap","tbl":0,"id":1,"tok":5},{"f":"ap","tbl":0,"id":1,"tok":6}]}"#;
    let limits = Limits {
        max_mops: 1,
        ..Limits::default()
    };
    assert_eq!(
        err(&doc(&[HEADER, op]), &limits),
        ParseError::Limit {
            line: 2,
            what: "micro-operations per transaction"
        }
    );
}

fn op_with(mop: &str) -> String {
    format!(r#"{{"index":0,"process":0,"session":0,"type":"ok","time":1,"txn":[{mop}]}}"#)
}

#[test]
fn list_limits() {
    let limits = Limits {
        max_list: 2,
        ..Limits::default()
    };
    let cases = [
        r#"{"f":"r","tbl":0,"id":1,"out":[1,2,3]}"#,
        r#"{"f":"ups","tbl":0,"id":1,"tok":3,"attr":0,"wbit":0,"grp":0,"out":[1,2,3]}"#,
        r#"{"f":"pr","tbl":0,"pred":{},"out":[{"id":1,"trace":[1],"attr":0},{"id":2,"trace":[2],"attr":0},{"id":3,"trace":[3],"attr":0}]}"#,
        r#"{"f":"pr","tbl":0,"pred":{},"out":[{"id":1,"trace":[1,2,3],"attr":0}]}"#,
    ];
    for mop in cases {
        assert_eq!(
            err(&doc(&[HEADER, &op_with(mop)]), &limits),
            ParseError::Limit {
                line: 2,
                what: "list length"
            },
            "{mop}"
        );
    }
    let ok = r#"{"f":"pr","tbl":0,"pred":{},"out":[{"id":1,"trace":[1,2],"attr":0}]}"#;
    assert!(read_history(&doc(&[HEADER, &op_with(ok)]), &limits).is_ok());
    let wide = HEADER.replace(r#"["t"]"#, r#"["a","b","c"]"#);
    assert_eq!(
        err(&doc(&[&wide]), &limits),
        ParseError::Limit {
            line: 1,
            what: "list length"
        }
    );
}

#[test]
fn table_index_checked() {
    let mop = r#"{"f":"ap","tbl":1,"id":1,"tok":5}"#;
    let e = err(&doc(&[HEADER, &op_with(mop)]), &Limits::default());
    assert!(matches!(e, ParseError::Malformed { line: 2, .. }), "{e}");
}

#[test]
fn depth_limit_and_utf8() {
    let limits = Limits {
        max_depth: 3,
        ..Limits::default()
    };
    // op {, txn [, mop {, out [ : depth 4.
    let mop = r#"{"f":"r","tbl":0,"id":1,"out":[1]}"#;
    assert_eq!(
        err(&doc(&[HEADER, &op_with(mop)]), &limits),
        ParseError::Limit {
            line: 2,
            what: "nesting depth"
        }
    );
    let deep = "[".repeat(200);
    assert_eq!(
        err(&doc(&[HEADER, &deep]), &Limits::default()),
        ParseError::Limit {
            line: 2,
            what: "nesting depth"
        }
    );
    let mut bytes = doc(&[HEADER]).into_bytes();
    bytes.extend_from_slice(b"{\"a\":\"\xff\"}\n");
    let e = read_history_from(&bytes[..], &Limits::default()).unwrap_err();
    assert!(matches!(e, ParseError::Malformed { line: 2, ref msg } if msg.contains("UTF-8")));
}

#[test]
fn streaming_matches_in_memory() {
    let text = doc(&[HEADER, OP, "", OP]);
    let r = std::io::BufReader::with_capacity(7, text.as_bytes());
    assert_eq!(
        read_history_from(r, &Limits::default()),
        read_history(&text, &Limits::default())
    );
}
