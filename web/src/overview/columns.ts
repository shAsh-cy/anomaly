/**
 * Display columns of a JSONL history, built in the timeline worker: per
 * operation its time, session, process and type, and per transaction its
 * invoke and completion. This reads fields; it infers nothing (the checker
 * does that). A completion is paired with the last open invoke of the same
 * process, as the history format defines.
 */

export const KIND = { invoke: 0, ok: 1, fail: 2, info: 3 } as const;
/** Outcome of a transaction: 0 when no completion was recorded. */
export const OPEN = 0;

export interface Columns {
  /** Operations read. */
  n: number;
  time: Float64Array;
  /** Rank of the operation's session among `sessionIds`. */
  session: Uint32Array;
  /** Rank of the operation's process among `processIds`. */
  process: Uint32Array;
  kind: Uint8Array;
  /** Distinct session ids, ascending. */
  sessionIds: Uint32Array;
  processIds: Uint32Array;
  /** Earliest and latest operation time. */
  t0: number;
  t1: number;
  /** Operations per kind, indexed by `KIND`. */
  kinds: [number, number, number, number];
  /** Non-empty lines that were not operations. */
  skipped: number;
  txns: Txns;
}

/** Transactions sorted by invoke time. */
export interface Txns {
  n: number;
  start: Float64Array;
  /** Completion time, NaN when none was recorded. */
  end: Float64Array;
  session: Uint32Array;
  process: Uint32Array;
  /** `KIND` of the completion, or `OPEN`. */
  outcome: Uint8Array;
  /** The invoke operation's `index` field. */
  invoke: Uint32Array;
  /** Longest completed duration, for window queries. */
  maxSpan: number;
}

export type ParseResult = { ok: true; columns: Columns } | { ok: false; reason: "not-jsonl" };

interface RawOp {
  index: number;
  process: number;
  session: number;
  kind: number;
  time: number;
}

function kindOf(t: unknown): number {
  switch (t) {
    case "invoke":
      return KIND.invoke;
    case "ok":
      return KIND.ok;
    case "fail":
      return KIND.fail;
    case "info":
      return KIND.info;
    default:
      return -1;
  }
}

/** The unsigned integer after `"key":` before position `limit`, or -1. */
function uintField(line: string, key: string, limit: number): number {
  const at = line.indexOf(key);
  if (at < 0 || at > limit) return -1;
  let i = at + key.length;
  while (line.charCodeAt(i) === 32) i++;
  let v = 0;
  const start = i;
  for (let c = line.charCodeAt(i); c >= 48 && c <= 57; c = line.charCodeAt(++i)) v = v * 10 + (c - 48);
  return i === start ? -1 : v;
}

function fastKind(line: string, limit: number): number {
  const at = line.indexOf('"type":"');
  if (at < 0 || at > limit) return -1;
  const end = line.indexOf('"', at + 8);
  return kindOf(line.slice(at + 8, end));
}

/** Top-level fields of one operation line; null when it is not one. */
export function readOp(line: string): RawOp | null {
  // Fast path: serde writes the scalar fields before "txn"; a key found
  // after it, or not at all, sends the line through JSON.parse.
  const txn = line.indexOf('"txn"');
  const limit = txn < 0 ? line.length : txn;
  const fast = {
    index: uintField(line, '"index":', limit),
    process: uintField(line, '"process":', limit),
    session: uintField(line, '"session":', limit),
    kind: fastKind(line, limit),
    time: uintField(line, '"time":', limit),
  };
  if (fast.index >= 0 && fast.process >= 0 && fast.session >= 0 && fast.kind >= 0 && fast.time >= 0) return fast;
  let v: unknown;
  try {
    v = JSON.parse(line);
  } catch {
    return null;
  }
  if (typeof v !== "object" || v === null) return null;
  const o = v as Record<string, unknown>;
  const num = (x: unknown): number => (typeof x === "number" && Number.isInteger(x) && x >= 0 ? x : -1);
  const op = { index: num(o["index"]), process: num(o["process"]), session: num(o["session"]), kind: kindOf(o["type"]), time: num(o["time"]) };
  return op.index >= 0 && op.process >= 0 && op.session >= 0 && op.kind >= 0 && op.time >= 0 ? op : null;
}

function isHeader(line: string): boolean {
  try {
    const v: unknown = JSON.parse(line);
    return typeof v === "object" && v !== null && !Array.isArray(v) && "v" in v && "tables" in v;
  } catch {
    return false;
  }
}

/** Ranks of `values` among their distinct values, and the distinct values. */
function rank(values: Uint32Array, n: number): { ranks: Uint32Array; ids: Uint32Array } {
  const ids = Uint32Array.from(new Set(values.subarray(0, n))).sort();
  const pos = new Map<number, number>();
  ids.forEach((id, i) => pos.set(id, i));
  const ranks = new Uint32Array(n);
  for (let i = 0; i < n; i++) ranks[i] = pos.get(values[i] ?? 0) ?? 0;
  return { ranks, ids };
}

/** Read a JSONL history (header line, then one operation per line). */
export function parseColumns(text: string): ParseResult {
  let cap = 1;
  for (let i = text.indexOf("\n"); i >= 0; i = text.indexOf("\n", i + 1)) cap++;
  const time = new Float64Array(cap);
  const sessionRaw = new Uint32Array(cap);
  const processRaw = new Uint32Array(cap);
  const kind = new Uint8Array(cap);
  const index = new Uint32Array(cap);
  const kinds: [number, number, number, number] = [0, 0, 0, 0];
  let n = 0;
  let skipped = 0;
  let header = false;
  let t0 = Infinity;
  let t1 = -Infinity;
  for (let start = 0; start < text.length; ) {
    let end = text.indexOf("\n", start);
    if (end < 0) end = text.length;
    const line = text.slice(start, end).trim();
    start = end + 1;
    if (line === "") continue;
    if (!header) {
      if (!isHeader(line)) return { ok: false, reason: "not-jsonl" };
      header = true;
      continue;
    }
    const op = readOp(line);
    if (op === null) {
      skipped++;
      continue;
    }
    time[n] = op.time;
    sessionRaw[n] = op.session;
    processRaw[n] = op.process;
    kind[n] = op.kind;
    index[n] = op.index;
    kinds[op.kind as 0 | 1 | 2 | 3]++;
    if (op.time < t0) t0 = op.time;
    if (op.time > t1) t1 = op.time;
    n++;
  }
  if (!header) return { ok: false, reason: "not-jsonl" };
  const s = rank(sessionRaw, n);
  const p = rank(processRaw, n);
  const cols = {
    n,
    time: time.subarray(0, n),
    session: s.ranks,
    process: p.ranks,
    kind: kind.subarray(0, n),
    sessionIds: s.ids,
    processIds: p.ids,
    t0: n === 0 ? 0 : t0,
    t1: n === 0 ? 0 : t1,
    kinds,
    skipped,
  };
  return { ok: true, columns: { ...cols, txns: pairTxns(cols, index.subarray(0, n)) } };
}

/** Pair invokes with completions per process and sort by invoke time. */
export function pairTxns(c: Omit<Columns, "txns" | "kinds" | "skipped" | "t0" | "t1">, index: Uint32Array): Txns {
  const open = new Int32Array(c.processIds.length).fill(-1);
  const invokeAt: number[] = [];
  const doneAt: number[] = [];
  for (let i = 0; i < c.n; i++) {
    const p = c.process[i] ?? 0;
    if (c.kind[i] === KIND.invoke) {
      const prev = open[p] ?? -1;
      if (prev >= 0) doneAt[prev] = -1;
      open[p] = invokeAt.length;
      invokeAt.push(i);
      doneAt.push(-1);
    } else {
      const t = open[p] ?? -1;
      if (t >= 0) doneAt[t] = i;
      open[p] = -1;
    }
  }
  const m = invokeAt.length;
  const order = Array.from({ length: m }, (_, k) => k);
  const startOf = (k: number): number => c.time[invokeAt[k] ?? 0] ?? 0;
  let sorted = true;
  for (let k = 1; k < m && sorted; k++) sorted = startOf(k - 1) <= startOf(k);
  if (!sorted) order.sort((a, b) => startOf(a) - startOf(b) || a - b);
  const t: Txns = {
    n: m,
    start: new Float64Array(m),
    end: new Float64Array(m),
    session: new Uint32Array(m),
    process: new Uint32Array(m),
    outcome: new Uint8Array(m),
    invoke: new Uint32Array(m),
    maxSpan: 0,
  };
  order.forEach((k, j) => {
    const inv = invokeAt[k] ?? 0;
    const done = doneAt[k] ?? -1;
    t.start[j] = c.time[inv] ?? 0;
    t.end[j] = done < 0 ? NaN : (c.time[done] ?? 0);
    t.session[j] = c.session[inv] ?? 0;
    t.process[j] = c.process[inv] ?? 0;
    t.outcome[j] = done < 0 ? OPEN : (c.kind[done] ?? OPEN);
    t.invoke[j] = index[inv] ?? 0;
    if (done >= 0) t.maxSpan = Math.max(t.maxSpan, (t.end[j] ?? 0) - (t.start[j] ?? 0));
  });
  return t;
}
