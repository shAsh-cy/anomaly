# 0026 Elle receives histories without `:index`

Status: accepted

## Context

Elle 0.2.7 (in elle-cli 0.1.11, pinned in
`tools/oracles/install-elle.sh`) can deadlock on a list-append history
whose operations carry `:index`. With `:index` present,
`jepsen.history/history` builds a `SparseHistory`. The G1a and G1b
searches (`elle/list_append.clj`, `g1a-cases` and `g1b-cases`) call
`jepsen.history/get-index` inside a fold, and on a sparse history
`get-index` starts a second fold that waits for the first. The JVM then
stays idle forever: a thread dump shows `main` parked in `Task.deref` and
the pool threads in `SparseHistory.get_index`.

elle-cli's own test suite skips twelve list-append cases for this
reason: `skipped-cases` in `test/elle_cli/elle_cli_test.clj` (lines 199
to 213 at the pinned commit), citing jepsen-io/elle#32. Anomaly's EDN
export (`anomaly convert --to elle`) writes `:index`, so every exported
history with a G1a or G1b candidate hung.

## Decision

Every Elle run that Anomaly starts gets the history without `:index`
entries: `without_index` in `crates/anomaly-cli/src/elle_session.rs`
for the `Elle` runner, and a `sed` filter in `tools/oracles/run-elle.sh`.
`jepsen.history` then assigns dense indices in file order, the order
Elle analyses in either way. Only the indices that Elle prints in its
explanations change. Anomaly's own export keeps `:index`.

`anomaly elle-reference` runs every elle-cli list-append test history
twice, as published and without `:index`, and records both
(`elle_pinned` and `elle_pinned_without_index` in
`evidence/oracles/elle-reference.json`). The pinned elle-cli gives the
verdict its suite expects on 24 of 32 cases as published (the other 8
hit the 20 s timeout of that command; whether the deadlock strikes
depends on thread timing, and an earlier run reproduced 25), and on 32
of 32 without `:index` (`docs/ORACLES.md`).

## Consequences

- No Elle run hangs on this bug, and the twelve cases elle-cli's suite
  skips can be compared.
- Verdicts are unchanged where both forms finish: on the cases that
  finish as published, the two runs agree.
- Elle's explanations name dense indices, not those of Anomaly's
  export. A reader who maps an Elle explanation back to Anomaly's
  history uses the operation's position in the file.
- When an Elle release fixes jepsen-io/elle#32, the filter can go; the
  reference command shows when the published form stops timing out.
