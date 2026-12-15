# Anomaly

Anomaly is a black-box checker for transactional isolation in SQL
databases. It runs a designed relational workload against a database,
records what each transaction asked for and what it got back, and decides
which isolation levels the recorded history is consistent with, from read
uncommitted to strict serializable. When a level is ruled out it reports
the anomaly (for example G2, write skew through a predicate read) with a
cycle of dependencies and a proof of every edge.

Its distinguishing part is predicates. Item-level checkers such as Elle and
adya infer dependencies between reads and writes of individual keys. A SQL
transaction that reads `WHERE attr >= 5` or `SELECT COUNT(*)` also depends
on rows it did not return. Anomaly infers those predicate dependencies in
polynomial time without SAT or SMT search, by designing the workload so
that the version a predicate read observed lies in a known interval of each
row's version order. The rules and their soundness argument are in
[docs/theory/SPEC.md](docs/theory/SPEC.md) and
[docs/theory/SOUNDNESS.md](docs/theory/SOUNDNESS.md).

The checker is one Rust crate (`anomaly-core`), used by the command line
tool, the planted-bug harness, the field experiments and, compiled to
WebAssembly, the web UI. The UI checks a history in the browser and never
sends it anywhere.

## Claims and evidence

Every number below is generated from files under `evidence/` by committed
commands; see [docs/STATUS.md](docs/STATUS.md) for every missed target.

<!-- evidence:begin -->
- C1 soundness: 0 violations against the brute-force oracle over 2,400,354 enumerated and random histories ([ENUMERATION](docs/theory/ENUMERATION.md)).
- C2 planted bugs: Anomaly detects 12 of 14 at least once, adya 10 of 14; false positives in unmutated controls: Anomaly 0, adya 0 ([PLANTED_BUGS](docs/PLANTED_BUGS.md)).
- C2 local PostgreSQL: at REPEATABLE READ, Anomaly reports a predicate G2 that adya does not see in 5 of 40 runs; 0 reports at SERIALIZABLE ([FIELD_STUDY](docs/FIELD_STUDY.md)).
- C3 scale: 1,000,000 operations (family D, items only) take 26.7 s to read and check against eight models, 1.94 times the parse floor (median, loaded host); adya takes 30.2 s on the same history. On families A and C at 114,324 operations the whole check takes at most 2.07 times the parse floor and the predicate stage at most 0.22 times ([BENCHMARKS](docs/BENCHMARKS.md)).
<!-- evidence:end -->

- **C1 soundness.** If the checker says a history is inconsistent with a
  level, no execution at that level could have produced it. Validated by
  comparing the checker with a brute-force oracle on every history within
  small bounds and on random histories
  ([ENUMERATION](docs/theory/ENUMERATION.md)).
- **C2 power.** On predicate workloads Anomaly finds anomalies that an
  item-level checker cannot see in the item projection of the same history
  ([PLANTED_BUGS](docs/PLANTED_BUGS.md), [FIELD_STUDY](docs/FIELD_STUDY.md),
  [ORACLES](docs/ORACLES.md)).
- **C3 scale.** Checking is polynomial and close to the cost of parsing for
  item workloads ([BENCHMARKS](docs/BENCHMARKS.md)).
- **C4 reproducibility.** Generators and the reference engine are
  deterministic, so every reference-engine result replays from its seed.
  Runs against PostgreSQL and the other engines are not deterministic;
  of those, only the histories committed under `evidence/` (the ones the
  docs discuss) replay, with `anomaly check`.

## Quick start (WSL or Linux)

Requirements: Rust (the toolchain is pinned in `rust-toolchain.toml`),
Node 26 for the web UI and generators, and for the integration tests a
local PostgreSQL build (`tools/oracles/env.sh` finds one under
`~/.local/opt/postgres`).

```sh
cargo build --release -p anomaly-cli
B=target/release/anomaly

# Check a history (JSONL; Elle EDN and elle-cli JSON are imported too).
$B check evidence/c2/histories/pg-rr-a-indexed-seed4.jsonl
$B check FILE --json > report.json
$B explain report.json 0

# Run a workload against a local target and check it.
$B init --target sqlite
$B run --target sqlite --workload c --seed 1 --duration 20s   # families A and E need row locks: use postgres

# Reproduce the evidence.
$B enumerate --preset small
$B plant --seeds 2 --budget 60 --out /tmp/planted
```

Gates: `make check-fast`, `make check`, `make full` (see
[CONTRIBUTING.md](CONTRIBUTING.md)). The web UI: `cd web && npm run dev`
after `web/scripts/build-wasm.sh`.

## Limitations

- The predicate rules are exact only for the designed workload (monotone
  `attr`, half-open ranges); bounded ranges are sound but incomplete. The
  checker reports fewer anomalies than exist: on random histories it finds
  about half of what the oracle finds.
- Soundness is validated within the oracle's bounds (a few transactions
  and rows) and argued on paper beyond them. One read-uncommitted shape is
  outside what the oracle can judge.
- Families A and C were measured up to about 114,000 operations, not at
  1,000,000: their aggregate sums grow with the history.
- Elle was not run in this build; Elle columns say "not run". Hosted
  targets were not run; their adapters are tested against local
  equivalents.
- No checker can prove a database correct: a consistent verdict means only
  that this history shows no anomaly.

## Related work

Elle (Kingsbury and Alvaro, PVLDB 2021) infers item dependencies from
list-append histories and covers Adya's formalism except predicates; adya
is a Rust checker in the same family. AWDIT, Plume, PolySI, Viper, Cobra
and related tools check key-value histories against weak and strong
levels. Anomaly uses Elle's append-only traces for items and adds
predicate inference on top.

Vbox (SAT) and Troubadour (SMT) handle predicates by search, and Troubadour
has a completeness result that Anomaly does not. TxCheck instruments SQL
statements, and Emme recovers version certificates from inside the
database. Anomaly stays black-box and avoids search by restricting the
workload. Details, sources and the novelty risk are in
[docs/RELATED_WORK.md](docs/RELATED_WORK.md).

## Licence

Dual-licensed under MIT ([LICENSE-MIT](LICENSE-MIT)) or Apache 2.0
([LICENSE-APACHE](LICENSE-APACHE)), at your option.
