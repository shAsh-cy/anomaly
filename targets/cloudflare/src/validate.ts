/** Strict schema validation of `POST /v1/txn` bodies. */
import { MAX_MOPS, MAX_SHORT_STRING, MAX_TABLES, MAX_WBIT } from "./limits";
import { isInitRequest } from "./plan";
import { SENTINEL_TABLE, tableAllowed } from "./tables";
import type { Backend, Mop, TxnRequest } from "./types";

type Obj = Record<string, unknown>;

class Invalid extends Error {}

function fail(): never {
  throw new Invalid("bad-request");
}

const I16_MIN = -32768;
const I16_MAX = 32767;
const SAFE = Number.MAX_SAFE_INTEGER;

/** A plain object with only `allowed` keys (suffix `?` marks optional ones). */
function shape(v: unknown, fields: readonly string[]): Obj {
  if (typeof v !== "object" || v === null || Array.isArray(v)) fail();
  const obj = v as Obj;
  const names = new Set(fields.map((f) => f.replace(/\?$/, "")));
  for (const k of Object.keys(obj)) if (!names.has(k)) fail();
  for (const f of fields) if (!f.endsWith("?") && !Object.hasOwn(obj, f)) fail();
  return obj;
}

function int(v: unknown, min: number, max: number): number {
  if (typeof v !== "number" || !Number.isSafeInteger(v) || v < min || v > max) fail();
  return v;
}

function pred(v: unknown): void {
  const p = shape(v, ["lo?", "hi?", "grp?"]);
  if (Object.hasOwn(p, "lo")) int(p.lo, -SAFE, SAFE);
  if (Object.hasOwn(p, "hi")) int(p.hi, -SAFE, SAFE);
  if (Object.hasOwn(p, "grp")) int(p.grp, I16_MIN, I16_MAX);
}

/** Per-field validators; `tables` bounds `tbl`. */
function checkField(name: string, v: unknown, tables: number): void {
  switch (name) {
    case "tbl": int(v, 0, tables - 1); return;
    case "id": case "tok": int(v, 0, SAFE); return;
    case "attr": int(v, -SAFE, SAFE); return;
    case "wbit": int(v, 0, MAX_WBIT); return;
    case "grp": int(v, I16_MIN, I16_MAX); return;
    case "lock": if (typeof v !== "boolean") fail(); return;
    case "out": if (v !== null) fail(); return;
    case "pred": pred(v); return;
    case "func": if (v !== "count" && v !== "sum") fail(); return;
    default: fail();
  }
}

/** Fields per micro-operation kind, mirroring `crates/anomaly-history/src/op.rs`. */
export const MOP_FIELDS: Readonly<Record<Mop["f"], readonly string[]>> = {
  r: ["f", "tbl", "id", "lock?", "out"],
  ap: ["f", "tbl", "id", "tok"],
  mv: ["f", "tbl", "id", "tok", "attr"],
  ins: ["f", "tbl", "id", "tok", "attr", "wbit", "grp"],
  del: ["f", "tbl", "id", "tok"],
  pr: ["f", "tbl", "pred", "lock?", "out"],
  agg: ["f", "tbl", "pred", "func", "out"],
  ups: ["f", "tbl", "id", "tok", "attr", "wbit", "grp", "out"],
};

function isKind(f: unknown): f is Mop["f"] {
  return typeof f === "string" && Object.hasOwn(MOP_FIELDS, f);
}

/** Validate one micro-operation against `tables` entries. */
export function validateMop(v: unknown, tables: number): Mop {
  if (typeof v !== "object" || v === null) fail();
  const f = (v as Obj).f;
  if (!isKind(f)) fail();
  const obj = shape(v, MOP_FIELDS[f]);
  for (const [k, val] of Object.entries(obj)) if (k !== "f") checkField(k, val, tables);
  // Every aggregate is restricted to one group (ADR 0013).
  if (f === "agg" && !Object.hasOwn(obj.pred as Obj, "grp")) fail();
  return { ...obj } as Mop;
}

function stringOrNull(v: unknown): string | null {
  if (v === null) return null;
  if (typeof v !== "string" || v.length === 0 || v.length > MAX_SHORT_STRING) fail();
  return v;
}

function tableList(v: unknown, allow: ReadonlySet<string>): string[] {
  // No request needs more tables than the allowlist holds.
  if (!Array.isArray(v) || v.length === 0 || v.length > Math.min(MAX_TABLES, allow.size)) fail();
  return v.map((t) => {
    if (typeof t !== "string" || !tableAllowed(t, allow)) fail();
    return t;
  });
}

function backend(v: unknown): Backend {
  if (v !== "d1" && v !== "do") fail();
  return v;
}

/** Micro-operations that never write, the only ones allowed on the sentinel. */
const READS: ReadonlySet<Mop["f"]> = new Set(["r", "pr", "agg"]);

/**
 * The sentinel is read-only for callers: the init request's single insert
 * is the only write it ever receives.
 */
function checkSentinel(req: TxnRequest): void {
  if (isInitRequest(req)) return;
  for (const m of req.txn) if (req.tables[m.tbl] === SENTINEL_TABLE && !READS.has(m.f)) fail();
}

/** Validate a parsed JSON body. Returns null when it is not acceptable. */
export function validateRequest(v: unknown, allow: ReadonlySet<string>): TxnRequest | null {
  try {
    const o = shape(v, ["backend", "tables", "txn", "bookmark", "level"]);
    const tables = tableList(o.tables, allow);
    if (!Array.isArray(o.txn) || o.txn.length === 0 || o.txn.length > MAX_MOPS) fail();
    const txn = o.txn.map((m) => validateMop(m, tables.length));
    const level = stringOrNull(o.level);
    if (level === null) fail();
    const req = { backend: backend(o.backend), tables, txn, bookmark: stringOrNull(o.bookmark), level };
    checkSentinel(req);
    return req;
  } catch (e) {
    if (e instanceof Invalid) return null;
    throw e;
  }
}
