# 0031 Benchmarks run behind a quiet-host guard

Status: accepted

## Context

The first benchmarks ran on a host with a load average of 15 to 30 on 6
CPUs, shared with other workloads. Absolute times from such a host are
noise: the same 1,000,000-operation family D check took between 20.6 s
and 55.4 s over five runs. Families A and C were not measured at
1,000,000 operations because their aggregate sums grew quadratically
(ADR 0013). Comparisons with adya were given as a ratio of medians even
where the ranges of the two tools overlapped.

## Decision

- Before every measured run (each Anomaly child process, each adya run
  and each Elle run), `anomaly bench` reads the 1-minute load average
  from `/proc/loadavg` and waits until it is below `--max-load` (default
  1.0), polling every 5 s for up to `--max-wait` seconds (default 600).
  If the load is still at or above the threshold, or cannot be read, the
  run is aborted, recorded with the reason and the load seen, and the
  harness moves on. The guard's load source and sleep are injected
  (`crates/anomaly-cli/src/bench/guard.rs`) and unit tested.
- Every run records the 1-minute load average at its start and end, the
  CPU count and total and available memory (`bench/host.rs`).
- `--smoke` disables the guard and marks the file as a smoke run; the
  generated document then says the times are not a measurement. The
  smoke stage in `make full` uses it so it never waits.
- One command (`scripts/gate/bench.sh full`) measures families A, C and
  D at 1,000, 10,000, 100,000 and 1,000,000 operations, five runs each,
  and writes one file, `evidence/bench/bench.json`: the parse floor,
  every stage `anomaly-core` reports, peak memory, and on family D adya
  and Elle (a JVM with `-Xmx` and `-XX:+ExitOnOutOfMemoryError`) with a
  timeout. Timeouts, out-of-memory ends and signals are recorded as such;
  after one, the remaining runs of that tool are skipped and listed.
- The serial executor computes sums per group as integers (ADR 0013) and
  keeps the existing cap of 32 live rows per table outside family D, so
  predicate results stay bounded and the history grows linearly.
- The generated document presents a difference between two tools as a
  win only when both have at least three completed runs and their
  minimum-to-maximum ranges do not overlap; otherwise it says "within
  noise" (`compare` in `scripts/gen/benchmarks.ts`, tested).

## Consequences

The guard counts the benchmark's own load: a long run raises the
1-minute average, so the next run may wait for it to decay (about one
minute from 2.7 to 1.0). A full run therefore takes longer than the sum
of its measurements. On a host that never becomes quiet every run is
aborted and the document lists them, rather than publishing noisy
numbers. The guard reads `/proc/loadavg`, so on a host without it every
guarded run is aborted; smoke runs still work.
