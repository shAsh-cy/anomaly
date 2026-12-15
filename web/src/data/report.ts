/**
 * Runtime checks for the generated history and report types. The types come
 * only from `src/gen/types.ts`; each check is annotated with its generated
 * type so a drift in the Rust contract fails type checking here.
 */
import type {
  AggFn,
  Anomaly,
  AnomalyClass,
  CycleBase,
  EdgeKind,
  EdgeSource,
  Family,
  Header,
  Justification,
  ModelVerdict,
  Mop,
  NonCycle,
  Op,
  OpType,
  OrderTag,
  Pred,
  PredRow,
  Report,
  RuleId,
  TxnRef,
  Verdict,
  VersionInfo,
  WitnessEdge,
} from "../gen/types";
import {
  arr,
  bool,
  type Check,
  int,
  allOf,
  literal,
  nonNegInt,
  nullable,
  num,
  obj,
  optional,
  str,
  tagged,
  tuple2,
} from "./guard";

export const predCheck: Check<Pred> = obj({
  lo: optional(int),
  hi: optional(int),
  grp: optional(int),
});

const edgeKind: Check<EdgeKind> = allOf<EdgeKind>()("ww", "wr", "rw", "realtime", "process", "session");
const edgeSource: Check<EdgeSource> = allOf<EdgeSource>()("item", "predicate", "order");
const ruleId: Check<RuleId> = allOf<RuleId>()(
  "item-ww",
  "item-wr",
  "item-rw",
  "H1",
  "H4-lo",
  "H4-hi",
  "H6",
  "H7",
  "Realtime",
  "Process",
  "Session",
);
const cycleBase: Check<CycleBase> = allOf<CycleBase>()(
  "G0",
  "G1c",
  "G-single",
  "G-single-predicate",
  "G-nonadjacent",
  "G-nonadjacent-predicate",
  "G2-item",
  "G2",
);
const orderTag: Check<OrderTag> = allOf<OrderTag>()("none", "process", "session", "realtime");
const nonCycle: Check<NonCycle> = allOf<NonCycle>()(
  "G1a",
  "G1a-predicate",
  "G1b",
  "internal",
  "internal-predicate",
  "predicate-mismatch",
  "aggregate-mismatch",
  "incompatible-order",
  "lifecycle-violation",
  "duplicate-element",
);

const versionInfo: Check<VersionInfo> = obj({
  token: nullable(int),
  tombstone: bool,
  attr: nullable(int),
  sat: nullable(bool),
  writer: nullable(nonNegInt),
});

export const justificationCheck: Check<Justification> = obj({
  rule: ruleId,
  tbl: nullable(nonNegInt),
  row: nullable(int),
  pred: nullable(predCheck),
  versions: arr(versionInfo),
  candidates: nullable(tuple2(nonNegInt, nonNegInt)),
  observed: nullable(nonNegInt),
  ops: arr(nonNegInt),
});

const witnessEdge: Check<WitnessEdge> = obj({
  from: nonNegInt,
  to: nonNegInt,
  kind: edgeKind,
  source: edgeSource,
  proof: justificationCheck,
});

const txnRef: Check<TxnRef> = obj({
  txn: nonNegInt,
  process: nonNegInt,
  session: nonNegInt,
  invoke: nonNegInt,
  complete: nullable(nonNegInt),
});

const anomalyClass: Check<AnomalyClass> = tagged<AnomalyClass>("kind", {
  cycle: obj({ kind: literal("cycle"), base: cycleBase, order: orderTag }),
  single: obj({ kind: literal("single"), which: nonCycle }),
});

const anomaly: Check<Anomaly> = obj({
  id: nonNegInt,
  class: anomalyClass,
  name: str,
  txns: arr(txnRef),
  edges: arr(witnessEdge),
  detail: str,
});

const modelVerdict: Check<ModelVerdict> = obj({
  model: str,
  verdict: allOf<Verdict>()("consistent", "inconsistent", "unknown"),
  anomalies: arr(nonNegInt),
});

export const reportCheck: Check<Report> = obj({
  v: int,
  models: arr(modelVerdict),
  weakest_ruled_out: nullable(str),
  anomalies: arr(anomaly),
  timings: arr(obj({ stage: str, nanos: num })),
  counts: obj({
    ops: nonNegInt,
    txns: nonNegInt,
    edges: nonNegInt,
    predicate_edges: nonNegInt,
    sccs: nonNegInt,
  }),
  budget_exhausted: bool,
});

export const headerCheck: Check<Header> = obj({
  v: int,
  workload: allOf<Family>()("a", "b", "c", "d", "e"),
  tables: arr(str),
  indexed: arr(str),
  target: str,
  seed: num,
});

const trace = nullable(arr(int));
const predRow: Check<PredRow> = obj({ id: int, trace: arr(int), attr: int });
const aggFn: Check<AggFn> = allOf<AggFn>()("count", "sum");

const mopCheck: Check<Mop> = tagged<Mop>("f", {
  r: obj({ f: literal("r"), tbl: nonNegInt, id: int, lock: optional(bool), out: trace }),
  ap: obj({ f: literal("ap"), tbl: nonNegInt, id: int, tok: int }),
  mv: obj({ f: literal("mv"), tbl: nonNegInt, id: int, tok: int, attr: int }),
  ins: obj({
    f: literal("ins"),
    tbl: nonNegInt,
    id: int,
    tok: int,
    attr: int,
    wbit: int,
    grp: int,
  }),
  del: obj({ f: literal("del"), tbl: nonNegInt, id: int, tok: int }),
  pr: obj({
    f: literal("pr"),
    tbl: nonNegInt,
    pred: predCheck,
    lock: optional(bool),
    out: nullable(arr(predRow)),
  }),
  agg: obj({ f: literal("agg"), tbl: nonNegInt, pred: predCheck, func: aggFn, out: nullable(str) }),
  ups: obj({
    f: literal("ups"),
    tbl: nonNegInt,
    id: int,
    tok: int,
    attr: int,
    wbit: int,
    grp: int,
    out: trace,
  }),
});

const opType: Check<OpType> = allOf<OpType>()("invoke", "ok", "fail", "info");

export const opCheck: Check<Op> = obj({
  index: nonNegInt,
  process: nonNegInt,
  session: nonNegInt,
  type: opType,
  time: num,
  txn: arr(mopCheck),
  endpoint: optional(str),
  error: optional(str),
});
