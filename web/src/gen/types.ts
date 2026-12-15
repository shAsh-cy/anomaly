// Generated from crates/anomaly-history by `make gen`. Do not edit.

export type Family = "a" | "b" | "c" | "d" | "e";

export type Header = { 
/**
 * Format version, currently 2 (ADR 0013: per-group weights).
 */
v: number, 
/**
 * Workload family that produced the history.
 */
workload: Family, 
/**
 * Table names used by the history.
 */
tables: Array<string>, 
/**
 * The subset of `tables` that carry a secondary index on `attr`.
 */
indexed: Array<string>, 
/**
 * Target label, for example `postgres-rr` or `refdb-si`.
 */
target: string, 
/**
 * Generator seed.
 */
seed: number, 
/**
 * Workload profile within the family, for example `skew` (`A-skew`);
 * absent for the family's default mix.
 */
profile?: string, };

export type Pred = { 
/**
 * Inclusive lower bound.
 */
lo?: number, 
/**
 * Inclusive upper bound.
 */
hi?: number, 
/**
 * Optional partition label.
 */
grp?: number, };

export type OpType = "invoke" | "ok" | "fail" | "info";

export type PredRow = { 
/**
 * Primary key.
 */
id: number, 
/**
 * Trace of the version read.
 */
trace: Array<number>, 
/**
 * `attr` of the version read.
 */
attr: number, };

export type AggFn = "count" | "sum";

export type Mop = { "f": "r", 
/**
 * Table index.
 */
tbl: number, 
/**
 * Primary key.
 */
id: number, 
/**
 * `SELECT ... FOR UPDATE`.
 */
lock?: boolean, 
/**
 * Trace read, or null if unknown.
 */
out: Array<number> | null, } | { "f": "ap", 
/**
 * Table index.
 */
tbl: number, 
/**
 * Primary key.
 */
id: number, 
/**
 * Token appended.
 */
tok: number, } | { "f": "mv", 
/**
 * Table index.
 */
tbl: number, 
/**
 * Primary key.
 */
id: number, 
/**
 * Token appended.
 */
tok: number, 
/**
 * New `attr`.
 */
attr: number, } | { "f": "ins", 
/**
 * Table index.
 */
tbl: number, 
/**
 * Primary key.
 */
id: number, 
/**
 * Insert token.
 */
tok: number, 
/**
 * Initial `attr`.
 */
attr: number, 
/**
 * Exponent of the row weight.
 */
wbit: number, 
/**
 * Partition label, fixed for the row's life.
 */
grp: number, } | { "f": "del", 
/**
 * Table index.
 */
tbl: number, 
/**
 * Primary key.
 */
id: number, 
/**
 * Tombstone token.
 */
tok: number, } | { "f": "pr", 
/**
 * Table index.
 */
tbl: number, 
/**
 * Predicate.
 */
pred: Pred, 
/**
 * `SELECT ... FOR UPDATE`.
 */
lock?: boolean, 
/**
 * Rows returned, or null if unknown.
 */
out: Array<PredRow> | null, } | { "f": "agg", 
/**
 * Table index.
 */
tbl: number, 
/**
 * Predicate.
 */
pred: Pred, 
/**
 * Function.
 */
func: AggFn, 
/**
 * Decimal result, or null if unknown.
 */
out: string | null, } | { "f": "ups", 
/**
 * Table index.
 */
tbl: number, 
/**
 * Primary key.
 */
id: number, 
/**
 * Token appended.
 */
tok: number, 
/**
 * `attr` used if the row is inserted.
 */
attr: number, 
/**
 * Weight exponent used if the row is inserted.
 */
wbit: number, 
/**
 * Partition label used if the row is inserted.
 */
grp: number, 
/**
 * Trace after the write, or null if unknown.
 */
out: Array<number> | null, };

export type Op = { 
/**
 * Position in the history, from 0.
 */
index: number, 
/**
 * Client process (one outstanding transaction at a time).
 */
process: number, 
/**
 * Session; a session may span processes and endpoints.
 */
session: number, 
/**
 * Lifecycle step.
 */
type: OpType, 
/**
 * Monotonic client time in nanoseconds.
 */
time: number, 
/**
 * Micro-operations.
 */
txn: Array<Mop>, 
/**
 * Endpoint label, for session hops (primary, replica, pooler).
 */
endpoint?: string, 
/**
 * Error text on `fail` or `info`.
 */
error?: string, };

export type CycleBase = "G0" | "G1c" | "G-single" | "G-single-predicate" | "G-nonadjacent" | "G-nonadjacent-predicate" | "G2-item" | "G2";

export type OrderTag = "none" | "process" | "session" | "realtime";

export type NonCycle = "G1a" | "G1a-predicate" | "G1b" | "internal" | "internal-predicate" | "predicate-mismatch" | "aggregate-mismatch" | "incompatible-order" | "lifecycle-violation" | "duplicate-element";

export type AnomalyClass = { "kind": "cycle", 
/**
 * Data-dependency class.
 */
base: CycleBase, 
/**
 * Order edges used.
 */
order: OrderTag, } | { "kind": "single", 
/**
 * Which one.
 */
which: NonCycle, };

export type EdgeKind = "ww" | "wr" | "rw" | "realtime" | "process" | "session";

export type EdgeSource = "item" | "predicate" | "order";

export type RuleId = "item-ww" | "item-wr" | "item-rw" | "H1" | "H4-lo" | "H4-hi" | "H6" | "H7" | "Realtime" | "Process" | "Session";

export type VersionInfo = { 
/**
 * Last token of the version, or null for `absent`.
 */
token: number | null, 
/**
 * Whether this version is the tombstone.
 */
tombstone: boolean, 
/**
 * `attr` of the version, if known.
 */
attr: number | null, 
/**
 * Whether the version satisfies the predicate (false for absent and tombstone).
 */
sat: boolean | null, 
/**
 * Index of the writing transaction, or null for `absent`.
 */
writer: number | null, };

export type Justification = { 
/**
 * Rule that produced the edge.
 */
rule: RuleId, 
/**
 * Table index, for data edges.
 */
tbl: number | null, 
/**
 * Row primary key, for data edges.
 */
row: number | null, 
/**
 * Predicate, for predicate edges.
 */
pred: Pred | null, 
/**
 * The row's known versions in order, for predicate edges.
 */
versions: Array<VersionInfo>, 
/**
 * Candidate interval `[lo, hi]` as indices into `versions` (H3).
 */
candidates: [number, number] | null, 
/**
 * The version the edge's read observed, as an index into `versions`.
 */
observed: number | null, 
/**
 * Operation indices that witnessed the facts used.
 */
ops: Array<number>, };

export type Verdict = "consistent" | "inconsistent" | "unknown";

export type ModelVerdict = { 
/**
 * Model name, for example `snapshot-isolation`.
 */
model: string, 
/**
 * Outcome.
 */
verdict: Verdict, 
/**
 * Ids of anomalies the model forbids.
 */
anomalies: Array<number>, };

export type WitnessEdge = { 
/**
 * Source transaction index.
 */
from: number, 
/**
 * Target transaction index.
 */
to: number, 
/**
 * Edge kind.
 */
kind: EdgeKind, 
/**
 * Item, predicate or order.
 */
source: EdgeSource, 
/**
 * Structured proof.
 */
proof: Justification, };

export type TxnRef = { 
/**
 * Transaction index (dense, assigned by the checker).
 */
txn: number, 
/**
 * Process.
 */
process: number, 
/**
 * Session.
 */
session: number, 
/**
 * Index of the invoke operation.
 */
invoke: number, 
/**
 * Index of the completion operation, if any.
 */
complete: number | null, };

export type Anomaly = { 
/**
 * Id unique within the report.
 */
id: number, 
/**
 * Class.
 */
class: AnomalyClass, 
/**
 * Elle-style class name.
 */
name: string, 
/**
 * Transactions involved, in cycle order for cycles.
 */
txns: Array<TxnRef>, 
/**
 * Witness edges, in cycle order for cycles.
 */
edges: Array<WitnessEdge>, 
/**
 * Plain-text detail for non-cycle anomalies.
 */
detail: string, };

export type StageTiming = { 
/**
 * Stage name.
 */
stage: string, 
/**
 * Nanoseconds.
 */
nanos: number, };

export type Counts = { 
/**
 * Operations read.
 */
ops: number, 
/**
 * Transactions.
 */
txns: number, 
/**
 * Graph edges.
 */
edges: number, 
/**
 * Predicate edges.
 */
predicate_edges: number, 
/**
 * Strongly connected components with more than one node.
 */
sccs: number, };

export type Report = { 
/**
 * Format version.
 */
v: number, 
/**
 * Verdict per requested model.
 */
models: Array<ModelVerdict>, 
/**
 * Weakest model the history is inconsistent with, if any.
 */
weakest_ruled_out: string | null, 
/**
 * Anomalies found.
 */
anomalies: Array<Anomaly>, 
/**
 * Stage timings.
 */
timings: Array<StageTiming>, 
/**
 * Sizes.
 */
counts: Counts, 
/**
 * Whether the cycle-search budget ran out.
 */
budget_exhausted: boolean, };
