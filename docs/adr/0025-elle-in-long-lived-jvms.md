# 0025 Elle runs in long-lived JVMs, with limits and derived per-model verdicts

Status: accepted

## Context

Elle (elle-cli 0.1.11, Elle 0.2.7, pinned in
`tools/oracles/install-elle.sh`) is the reference checker for list-append
histories. Four problems showed up when it was first run on Anomaly's
histories:

1. JVM start-up and loading Elle take seconds per process on a loaded
   host. elle-cli accepts several files per invocation, but an exception
   on one file ends the whole run (`System/exit 255`), it has no
   per-file time limit, and its JSON output does not name the file.
2. Elle can deadlock on histories whose operations carry `:index`
   (ADR 0026), and nothing bounded how long a check could take.
3. A large history can exhaust the heap; a hang or an out-of-memory
   error must not look like a verdict or like a generic error.
4. Checking each history against each of eight models costs eight Elle
   runs.

## Decision

- Every Elle check runs in a JVM that executes
  `tools/oracles/elle-batch.clj` (embedded in the binary). The driver
  parses elle-cli's own command-line options (`elle_cli.cli/opts`) and
  checks one file per request with elle-cli's own reader and
  `check-history`, so a verdict equals that of `java -jar elle-cli.jar`
  with the same arguments. JVMs are pooled, one per concurrent caller,
  and killed when the `Elle` value is dropped
  (`crates/anomaly-cli/src/elle_jvm.rs`).
- Each request has a timeout (default 300 s, `ANOMALY_ELLE_TIMEOUT` or a
  command flag). When it passes, the JVM is killed and the result is
  `timeout`. Each JVM has a heap limit (`-Xmx`, default `1g`,
  `ANOMALY_ELLE_HEAP` or a flag) and `-XX:+ExitOnOutOfMemoryError`; the
  result is then `out-of-memory`. Both are statuses of their own, never
  `error`, and the limits are recorded in every evidence file
  (`elle_config`). As a second guard the driver halts its own JVM 30 s
  after a request's deadline, so a JVM never outlives a parent that
  stopped waiting.
- Elle receives the item projection's EDN without `:index` entries
  (ADR 0026).
- `Elle::check(h, model)` runs Elle against one model, as before.
  `Elle::check_models(h, models)` runs Elle once per group of models that
  share a dependency graph in Elle (`elle.txn/additional-graphs`: plain,
  with process order, with real-time order), against the group's
  strongest model: serializable for read-uncommitted to serializable,
  strong-session-serializable for the two strong-session models, and
  strict-serializable alone. Each member's verdict is derived from the
  anomalies the group's run found, with Elle's own functions and rule
  (`elle.txn/result-map`): `false` if a found anomaly is in
  `prohibited-anomaly-types` for the member, `unknown` if one is in
  `reportable-anomaly-types`, `true` otherwise. `anomaly differential`
  uses `check_models` by default and `--elle-per-model` for one run per
  model.
- One run against strict-serializable for all eight models was tried
  first and rejected: on a development sample it gave different verdicts
  than per-model runs. Real-time edges made the graph non-empty where
  weaker models' runs report `unknown` (`empty-transaction-graph`), and a
  cycle classified as `G-single-item-realtime` hid a `-process` anomaly
  that strong-session-serializable forbids. Per group, the verdicts are
  compared with per-model runs on every gate run
  (`anomaly differential --elle-crosscheck N`, recorded as
  `elle_crosscheck` in the results; `docs/ORACLES.md`).

## Consequences

- Hundreds of histories per minute instead of one JVM per check. The
  planted-bug harness and `experiment c2` keep calling `Elle::check` and
  gain the timeout, heap limit and pooling unchanged.
- Three Elle runs per history instead of eight. The `--elle-per-model`
  cross-check is the evidence that derived verdicts equal per-model
  runs; if they ever differ, per-model runs are the reference.
- A history on which Elle hangs or runs out of memory is reported as a
  finding with its status and is never counted as agreement or
  disagreement.
