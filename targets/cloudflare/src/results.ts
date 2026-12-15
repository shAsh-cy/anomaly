/** Map rows returned by SQLite back to micro-operation results. */
import type { Mop, PredRow, Row } from "./types";

/** Raised when stored data does not have the expected shape. */
export class CorruptRow extends Error {}

const TOKEN_RE = /^(0|[1-9][0-9]{0,15})$/;
const WEIGHT_RE = /^[1-9][0-9]*$/;

/** Parse a stored comma-separated trace into tokens. */
export function parseTrace(v: unknown): number[] {
  if (typeof v !== "string") throw new CorruptRow("trace");
  return v.split(",").map((s) => {
    const n = Number(s);
    if (!TOKEN_RE.test(s) || !Number.isSafeInteger(n)) throw new CorruptRow("token");
    return n;
  });
}

function safeInt(v: unknown): number {
  if (typeof v !== "number" || !Number.isSafeInteger(v)) throw new CorruptRow("integer");
  return v;
}

/** Exact sum of the weights of the matching rows, read back as decimal text. */
export function sumWeights(rows: readonly Row[]): string {
  let total = 0n;
  for (const r of rows) {
    const w = r.w;
    if (typeof w !== "string" || !WEIGHT_RE.test(w)) throw new CorruptRow("weight");
    total += BigInt(w);
  }
  return total.toString();
}

function predRows(rows: readonly Row[]): PredRow[] {
  return rows.map((r) => ({ id: safeInt(r.id), trace: parseTrace(r.trace), attr: safeInt(r.attr) }));
}

function traceOrEmpty(rows: readonly Row[]): number[] {
  const first = rows[0];
  return first === undefined ? [] : parseTrace(first.trace);
}

/** The micro-operation echoed with `out` filled from its statement's rows. */
export function fillOut(m: Mop, rows: readonly Row[]): Mop {
  switch (m.f) {
    case "r":
      return { ...m, out: traceOrEmpty(rows) };
    case "ups":
      if (rows.length !== 1) throw new CorruptRow("returning");
      return { ...m, out: traceOrEmpty(rows) };
    case "pr":
      return { ...m, out: predRows(rows) };
    case "agg":
      if (m.func === "sum") return { ...m, out: sumWeights(rows) };
      return { ...m, out: String(safeInt(rows[0]?.n)) };
    default:
      return { ...m };
  }
}
