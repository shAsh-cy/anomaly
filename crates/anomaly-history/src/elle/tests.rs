use super::*;
use crate::op::{Mop, Op, OpType};
use crate::rng::SplitMix64;

fn lim() -> Limits {
    Limits::default()
}

fn ap(id: u64, tok: u64) -> Mop {
    Mop::Ap { tbl: 0, id, tok }
}

fn r(id: u64, out: Option<Vec<u64>>) -> Mop {
    Mop::R {
        tbl: 0,
        id,
        lock: false,
        out,
    }
}

fn op(index: u64, process: u32, kind: OpType, time: u64, txn: Vec<Mop>) -> Op {
    Op {
        index,
        process,
        session: process,
        kind,
        time,
        txn,
        endpoint: None,
        error: None,
    }
}

const EDN: &str = r"
; a small history
{:type :invoke, :f :txn, :value [[:append 1 2] [:r 1 nil]], :process 0, :time 10, :index 0}
{:type :invoke, :f :start, :value nil, :process :nemesis, :time 11, :index 1}
{:type :ok, :f :txn, :value [[:append 1 2] [:r 1 [2]]], :process 0, :time 12, :index 2}
{:type :invoke, :f :txn, :value [[:r 3 nil] [:r 1 nil]], :process 1, :index 3}
{:type :ok, :f :txn, :value [[:r 3 nil] [:r 1 []]], :process 1, :time 14, :index 4}
{:type :invoke, :f :txn, :value [[:append 3 4]], :process 2, :time 15}
{:type :info, :f :txn, :value [[:append 3 4] [:r 3 nil]], :process 2, :time 16, :error :timeout}
";

fn expected() -> History {
    let mut info = op(5, 2, OpType::Info, 16, vec![ap(3, 4), r(3, None)]);
    info.error = Some(":timeout".into());
    History {
        header: build::elle_header(),
        ops: vec![
            op(0, 0, OpType::Invoke, 10, vec![ap(1, 2), r(1, None)]),
            op(1, 0, OpType::Ok, 12, vec![ap(1, 2), r(1, Some(vec![2]))]),
            op(2, 1, OpType::Invoke, 0, vec![r(3, None), r(1, None)]),
            op(
                3,
                1,
                OpType::Ok,
                14,
                vec![r(3, Some(vec![])), r(1, Some(vec![]))],
            ),
            op(4, 2, OpType::Invoke, 15, vec![ap(3, 4)]),
            info,
        ],
    }
}

#[test]
fn imports_edn_with_direct_tokens() {
    assert_eq!(import_edn(EDN, &lim()).unwrap(), expected());
    let wrapped = format!("[{EDN}]");
    assert_eq!(import_edn(&wrapped, &lim()).unwrap(), expected());
}

#[test]
fn imports_json_forms() {
    let lines = [
        r#"{"type":"invoke","f":"txn","value":[["append",1,2],["r",1,null]],"process":0,"time":10,"index":0}"#,
        r#"{"type":"invoke","f":"start","value":null,"process":"nemesis","time":11}"#,
        r#"{"type":"ok","f":"txn","value":[["append",1,2],["r",1,[2]]],"process":0,"time":12}"#,
        r#"{"type":"invoke","f":"txn","value":[["r",3,null],["r",1,null]],"process":1}"#,
        r#"{"type":"ok","f":"txn","value":[["r",3,null],["r",1,[]]],"process":1,"time":14}"#,
        r#"{"type":"invoke","f":"txn","value":[["append",3,4]],"process":2,"time":15}"#,
        r#"{"type":"info","f":"txn","value":[["append",3,4],["r",3,null]],"process":2,"time":16,"error":":timeout"}"#,
    ];
    let jsonl = lines.join("\n");
    assert_eq!(import_json(&jsonl, &lim()).unwrap(), expected());
    let array = format!("[{}]", lines.join(",\n"));
    assert_eq!(import_json(&array, &lim()).unwrap(), expected());
    assert!(matches!(
        import_json("{\"a\":", &lim()),
        Err(ElleError::Syntax { .. })
    ));
    let float = r#"{"type":"ok","f":"txn","value":[],"process":0,"time":1.5}"#;
    assert!(matches!(
        import_json(float, &lim()),
        Err(ElleError::Shape { .. })
    ));
}

#[test]
fn interns_when_values_repeat_across_keys() {
    let src = r#"
{:type :ok, :f :txn, :process 0, :value [[:append 1 5] [:append 2 5]]}
{:type :ok, :f :txn, :process 1, :value [[:r 2 [5 9]] [:r 1 [5]] [:append 3 "s"] [:append 3 :k] [:append 3 -1]]}
"#;
    let h = import_edn(src, &lim()).unwrap();
    assert_eq!(h.ops[0].txn, vec![ap(1, 1), ap(2, 2)]);
    assert_eq!(
        h.ops[1].txn,
        vec![
            r(2, Some(vec![2, 3])),
            r(1, Some(vec![1])),
            ap(3, 4),
            ap(3, 5),
            ap(3, 6)
        ]
    );
    // A read value under another key's value forces interning too.
    let src = "{:type :ok, :f :txn, :process 0, :value [[:append 1 5] [:r 2 [5]]]}";
    let h = import_edn(src, &lim()).unwrap();
    assert_eq!(h.ops[0].txn, vec![ap(1, 1), r(2, Some(vec![2]))]);
}

#[test]
fn fail_reads_and_errors() {
    let src =
        r#"{:type :fail, :f :txn, :process 0, :value [[:r 1 nil] [:r 1 [7]]], :error "conflict"}"#;
    let h = import_edn(src, &lim()).unwrap();
    assert_eq!(h.ops[0].txn, vec![r(1, None), r(1, Some(vec![7]))]);
    assert_eq!(h.ops[0].error.as_deref(), Some("conflict"));
    let src = "{:type :ok, :f :txn, :process 0, :value nil, :error [:a {:b 1}]}";
    let h = import_edn(src, &lim()).unwrap();
    assert_eq!(h.ops[0].txn, Vec::<Mop>::new());
    assert_eq!(h.ops[0].error.as_deref(), Some("[:a {:b 1}]"));
}

#[test]
fn rejects_bad_shapes() {
    let bad = [
        "{:type :ok, :f :txn, :process 0, :value [[:append -1 2]]}",
        "{:type :ok, :f :txn, :process 0, :value [[:append :k 2]]}",
        "{:type :ok, :f :txn, :process 0, :value [[:w 1 2]]}",
        "{:type :ok, :f :txn, :process 0, :value [[:append 1]]}",
        "{:type :ok, :f :txn, :process 0, :value [[:append 1 [2]]]}",
        "{:type :ok, :f :txn, :process 0, :value [[:r 1 7]]}",
        "{:type :ok, :f :txn, :process 0, :value 7}",
        "{:type :weird, :f :txn, :process 0, :value []}",
        "{:f :txn, :process 0, :value []}",
        "{:type :ok, :f :txn, :process -1, :value []}",
        "{:type :ok, :f :txn, :process 0, :time -5, :value []}",
        "{:type :ok, :f :txn, :process 0, :time :x, :value []}",
        "[1 2]",
    ];
    for src in bad {
        assert!(
            matches!(import_edn(src, &lim()), Err(ElleError::Shape { .. })),
            "{src}"
        );
    }
    let e = import_edn("{:index 9, :type :x, :f :txn, :process 0}", &lim()).unwrap_err();
    assert!(e.to_string().contains(":index 9"), "{e}");
    assert!(matches!(
        import_edn("#{1 2}", &lim()),
        Err(ElleError::Syntax { .. })
    ));
}

#[test]
fn enforces_limits() {
    let one = "{:type :ok, :f :txn, :process 0, :value [[:append 1 2] [:r 1 [2]]]}\n";
    let two = one.repeat(2);
    let small = |f: fn(&mut Limits)| {
        let mut l = lim();
        f(&mut l);
        l
    };
    let cases: [(Limits, &str); 5] = [
        (small(|l| l.max_bytes = 10), "file size"),
        (small(|l| l.max_ops = 1), "operation count"),
        (small(|l| l.max_list = 1), "list length"),
        (small(|l| l.max_depth = 2), "nesting depth"),
        (small(|l| l.max_ops = 0), "list length"),
    ];
    for (l, what) in cases {
        assert_eq!(
            import_edn(&two, &l),
            Err(ElleError::Limit { what }),
            "{what}"
        );
    }
    let l = small(|l| l.max_mops = 1);
    assert!(matches!(import_edn(one, &l), Err(ElleError::Shape { .. })));
    let json = r#"{"type":"ok","f":"txn","value":[["append",1,2],["r",1,[2]]],"process":0}"#;
    let l = small(|l| l.max_depth = 2);
    assert_eq!(
        import_json(json, &l),
        Err(ElleError::Limit {
            what: "nesting depth"
        })
    );
    let l = small(|l| l.max_list = 1);
    assert_eq!(
        import_json(json, &l),
        Err(ElleError::Limit {
            what: "list length"
        })
    );
    let l = small(|l| l.max_ops = 0);
    assert!(import_json(json, &l).is_err());
}

#[test]
fn exports_edn() {
    let mut h = expected();
    h.ops[1].txn.push(Mop::Ins {
        tbl: 0,
        id: 9,
        tok: 90,
        attr: 0,
        wbit: 0,
        grp: 0,
    });
    h.ops[1].txn.push(Mop::Ups {
        tbl: 0,
        id: 9,
        tok: 91,
        attr: 0,
        wbit: 0,
        grp: 0,
        out: Some(vec![90, 91]),
    });
    let text = export_edn(&h).unwrap();
    let line = text.lines().nth(1).unwrap();
    assert_eq!(
        line,
        "{:index 1, :type :ok, :f :txn, :process 0, :time 12, :value [[:append 1 2] [:r 1 [2]] [:append 9 90] [:append 9 91] [:r 9 [90 91]]]}"
    );
    assert!(
        text.lines()
            .last()
            .unwrap()
            .ends_with(", :error \":timeout\"}")
    );
    let mut bad = expected();
    bad.ops[2].txn.push(Mop::Del {
        tbl: 0,
        id: 1,
        tok: 77,
    });
    assert!(matches!(
        export_edn(&bad),
        Err(ElleError::Export { index: 2, .. })
    ));
    let mut two = expected();
    two.ops[3].txn.push(Mop::Ap {
        tbl: 1,
        id: 1,
        tok: 78,
    });
    assert!(matches!(
        export_edn(&two),
        Err(ElleError::Export { index: 3, .. })
    ));
}

/// A random list-append history with globally unique tokens, sessions
/// equal to processes and results only where import produces them.
fn random_history(rng: &mut SplitMix64) -> History {
    let mut ops = Vec::new();
    let mut next_tok = 1;
    let mut lists: std::collections::BTreeMap<u64, Vec<u64>> =
        std::collections::BTreeMap::default();
    for _ in 0..rng.below(12) {
        let process = u32::try_from(rng.below(3)).unwrap();
        let mut inv = Vec::new();
        let mut done = Vec::new();
        for _ in 0..rng.below(4) {
            let key = rng.below(4);
            if rng.chance(1, 2) {
                next_tok += rng.below(3);
                inv.push(ap(key, next_tok));
                done.push(ap(key, next_tok));
                lists.entry(key).or_default().push(next_tok);
                next_tok += 1;
            } else {
                inv.push(r(key, None));
                done.push(r(key, Some(lists.get(&key).cloned().unwrap_or_default())));
            }
        }
        let time = rng.below(1000);
        let i = ops.len() as u64;
        ops.push(op(i, process, OpType::Invoke, time, inv));
        let kind = [OpType::Ok, OpType::Fail, OpType::Info][usize::try_from(rng.below(3)).unwrap()];
        let mut c = op(i + 1, process, kind, time + 1, done);
        if kind != OpType::Ok {
            c.error = Some("e \"q\"\n".into());
        }
        ops.push(c);
    }
    History {
        header: build::elle_header(),
        ops,
    }
}

#[test]
fn round_trip_import_export() {
    let mut rng = SplitMix64::new(42);
    for _ in 0..300 {
        let h = random_history(&mut rng);
        let text = export_edn(&h).unwrap();
        assert_eq!(import_edn(&text, &lim()).unwrap(), h, "{text}");
    }
}

#[test]
fn no_panic_on_random_input() {
    let alphabet = b"{}[]()#:;,\"\\ \n-+0123456789Nnil:type:ok:f:txn:append:r:process";
    let base = format!("{EDN}\n[{EDN}]");
    let mut rng = SplitMix64::new(7);
    let small = Limits {
        max_depth: 3,
        max_list: 3,
        max_ops: 3,
        ..lim()
    };
    for i in 0..3000 {
        let mut v: Vec<u8> = if i % 2 == 0 {
            (0..rng.below(200))
                .map(|_| alphabet[usize::try_from(rng.below(alphabet.len() as u64)).unwrap()])
                .collect()
        } else {
            base.as_bytes().to_vec()
        };
        for _ in 0..rng.below(8) {
            let at = usize::try_from(rng.below(v.len() as u64 + 1)).unwrap();
            let b = alphabet[usize::try_from(rng.below(alphabet.len() as u64)).unwrap()];
            if rng.chance(1, 2) && at < v.len() {
                v.remove(at);
            } else {
                v.insert(at, b);
            }
        }
        let s = String::from_utf8_lossy(&v);
        for l in [lim(), small] {
            let _ = import_edn(&s, &l);
            let _ = import_json(&s, &l);
        }
    }
}

/// elle-cli's own test histories have no `:f`; its list-append checker
/// reads every operation as a transaction.
#[test]
fn operations_without_f_are_transactions() {
    // Shape of elle-cli's test-data/list-append-anomaly-g1a-aborted-read.json.
    let json = r#"[{"index":0,"process":0,"type":"invoke","value":[["append",1,1]]},
 {"index":1,"process":0,"type":"fail","value":[["append",1,1]]},
 {"index":2,"process":1,"type":"invoke","value":[["r",1,null]]},
 {"index":3,"process":1,"type":"ok","value":[["r",1,[1]]]}]"#;
    let h = import_json(json, &lim()).unwrap();
    assert_eq!(
        h.ops,
        vec![
            op(0, 0, OpType::Invoke, 0, vec![ap(1, 1)]),
            op(1, 0, OpType::Fail, 0, vec![ap(1, 1)]),
            op(2, 1, OpType::Invoke, 0, vec![r(1, None)]),
            op(3, 1, OpType::Ok, 0, vec![r(1, Some(vec![1]))]),
        ]
    );
    // Shape of elle-cli's test-data/list-append-gh-30.edn.
    let edn = "{:index 1, :type :invoke, :process 2, :value [[ :append 4 2] [ :append 5 5] ]}
{:index 4, :type :ok, :process 2, :value [[ :append 4 2] [ :append 5 5] ]}";
    let h = import_edn(edn, &lim()).unwrap();
    assert_eq!(h.ops.len(), 2);
    assert_eq!(h.ops[1].txn, vec![ap(4, 2), ap(5, 5)]);
    // Same history with `:f :txn` written out: same import.
    let with_f = edn.replace(":type", ":f :txn, :type");
    assert_eq!(import_edn(&with_f, &lim()).unwrap(), h);
    // Another `:f` is still skipped.
    let other = edn.replace(":type", ":f :read, :type");
    assert_eq!(import_edn(&other, &lim()).unwrap().ops.len(), 0);
}

#[test]
fn operations_without_f_or_transaction_are_rejected_with_a_line() {
    let edn =
        "{:type :invoke, :f :txn, :process 0, :value []}\n\n{:type :ok, :process 0, :value nil}";
    assert_eq!(
        import_edn(edn, &lim()),
        Err(ElleError::Shape {
            pos: 1,
            line: Some(3),
            msg: "no :f, and :value is not a vector of micro-operations (expected a transaction)"
                .into(),
        })
    );
    let wrapped = "[{:type :ok, :process 0, :value [[:r 1 nil]]}\n {:type :ok, :process 0}]";
    let e = import_edn(wrapped, &lim()).unwrap_err();
    assert!(
        matches!(
            e,
            ElleError::Shape {
                pos: 1,
                line: Some(2),
                ..
            }
        ),
        "{e:?}"
    );
    assert!(
        e.to_string()
            .starts_with("line 2: operation 1 of the input"),
        "{e}"
    );
    let jsonl =
        "{\"type\":\"ok\",\"process\":0,\"value\":[]}\n{\"type\":\"ok\",\"process\":0,\"value\":5}";
    assert!(matches!(
        import_json(jsonl, &lim()),
        Err(ElleError::Shape {
            pos: 1,
            line: Some(2),
            ..
        })
    ));
    let array = "[{\"type\":\"ok\",\"process\":0,\"value\":[[\"r\",1,[\"a,]\"]]]},\n {\"type\":\"ok\",\"process\":0,\"value\":null}]";
    let e = import_json(array, &lim());
    assert!(
        matches!(
            e,
            Err(ElleError::Shape {
                pos: 1,
                line: Some(2),
                ..
            })
        ),
        "{e:?}"
    );
    // Micro-operations that are not list-append ones are rejected too.
    let bad = "{:type :ok, :process 0, :value [[:w 1 2]]}";
    assert!(matches!(
        import_edn(bad, &lim()),
        Err(ElleError::Shape {
            pos: 0,
            line: Some(1),
            ..
        })
    ));
}
