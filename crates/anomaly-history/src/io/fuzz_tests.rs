//! Fuzz-style robustness test: random and mutated inputs must never panic.

use super::*;
use crate::rng::SplitMix64;

const VALID: &str = concat!(
    r#"{"v":2,"workload":"a","tables":["t","u"],"indexed":["t"],"target":"x","seed":1}"#,
    "\n",
    r#"{"index":0,"process":0,"session":0,"type":"invoke","time":1,"txn":[{"f":"ins","tbl":0,"id":1,"tok":1,"attr":0,"wbit":0,"grp":0},{"f":"r","tbl":1,"id":2,"out":null}]}"#,
    "\n",
    r#"{"index":1,"process":0,"session":0,"type":"ok","time":2,"txn":[{"f":"pr","tbl":0,"pred":{"lo":0},"out":[{"id":1,"trace":[1],"attr":0}]},{"f":"agg","tbl":0,"pred":{"grp":0},"func":"sum","out":"1"}]}"#,
    "\n",
);

const ALPHABET: &[u8] = b"{}[]\",:0123456789-.eE\\ \n\r\tnulltruefalse\"f\"\"r\"";

fn random_bytes(rng: &mut SplitMix64) -> Vec<u8> {
    let len = rng.below(300);
    (0..len)
        .map(|_| {
            if rng.chance(1, 4) {
                rng.next_u64().to_le_bytes()[0]
            } else {
                let i = usize::try_from(rng.below(ALPHABET.len() as u64)).unwrap();
                ALPHABET[i]
            }
        })
        .collect()
}

fn mutate(rng: &mut SplitMix64, base: &[u8]) -> Vec<u8> {
    let mut v = base.to_vec();
    let edits = 1 + rng.below(6);
    for _ in 0..edits {
        let n = v.len() as u64;
        let at = usize::try_from(rng.below(n + 1)).unwrap();
        match rng.below(4) {
            0 if at < v.len() => {
                v.remove(at);
            }
            1 => {
                let i = usize::try_from(rng.below(ALPHABET.len() as u64)).unwrap();
                v.insert(at, ALPHABET[i]);
            }
            2 if at < v.len() => v[at] = rng.next_u64().to_le_bytes()[0],
            _ => {
                let end = (at + 20).min(v.len());
                let chunk = v[at..end].to_vec();
                v.splice(at..at, chunk);
            }
        }
    }
    v
}

fn exercise(bytes: &[u8]) {
    let small = Limits {
        max_bytes: 400,
        max_line: 200,
        max_ops: 3,
        max_mops: 2,
        max_list: 2,
        max_depth: 4,
    };
    for limits in [Limits::default(), small] {
        let _ = read_history_from(bytes, &limits);
        let _ = read_history_from(std::io::BufReader::with_capacity(3, bytes), &limits);
        let _ = read_history(&String::from_utf8_lossy(bytes), &limits);
    }
}

#[test]
fn no_panic_on_random_or_mutated_input() {
    assert!(read_history(VALID, &Limits::default()).is_ok());
    let mut rng = SplitMix64::new(0x00A1_10A1);
    for _ in 0..2000 {
        exercise(&random_bytes(&mut rng));
    }
    for _ in 0..2000 {
        exercise(&mutate(&mut rng, VALID.as_bytes()));
    }
}
