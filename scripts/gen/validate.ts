// Shape checks replicating web/src/data/schemas.ts (the reference), so the
// generators can be validated with Node alone. Keep the two in step.
import { readdirSync } from "node:fs";
import { type Json, readObj, rel } from "./lib.ts";

type Check = (v: Json | undefined, path: string) => void;

function fail(path: string, msg: string): never {
  throw new Error(`${path}: ${msg}`);
}
const str: Check = (v, p) => { if (typeof v !== "string") fail(p, "expected a string"); };
const num: Check = (v, p) => { if (typeof v !== "number" || !Number.isFinite(v)) fail(p, "expected a number"); };
const bool: Check = (v, p) => { if (typeof v !== "boolean") fail(p, "expected a boolean"); };
const nonNegInt: Check = (v, p) => { if (typeof v !== "number" || !Number.isInteger(v) || v < 0) fail(p, "expected a non-negative integer"); };
const rate: Check = (v, p) => { num(v, p); if ((v as number) < 0 || (v as number) > 1) fail(p, "expected a rate"); };
const nullable = (c: Check): Check => (v, p) => { if (v !== null) c(v, p); };
const literal = (...xs: string[]): Check => (v, p) => { if (typeof v !== "string" || !xs.includes(v)) fail(p, `expected one of ${xs.join(", ")}`); };
const arr = (c: Check): Check => (v, p) => {
  if (!Array.isArray(v)) fail(p, "expected an array");
  v.forEach((x, i) => { c(x, `${p}[${i}]`); });
};
const obj = (shape: Record<string, Check>): Check => (v, p) => {
  if (typeof v !== "object" || v === null || Array.isArray(v)) fail(p, "expected an object");
  for (const k of Object.keys(shape)) shape[k]?.(v[k], `${p}.${k}`);
};
const dict = (c: Check): Check => (v, p) => {
  if (typeof v !== "object" || v === null || Array.isArray(v)) fail(p, "expected an object");
  for (const k of Object.keys(v)) c(v[k], `${p}.${k}`);
};
const re = (r: RegExp): Check => (v, p) => { str(v, p); if (!r.test(v as string)) fail(p, `does not match ${String(r)}`); };
const anyObj: Check = (v, p) => { if (typeof v !== "object" || v === null || Array.isArray(v)) fail(p, "expected an object"); };

const meta = { v: literal1(), generated_by: str, generated_at: str };
function literal1(): Check { return (v, p) => { if (v !== 1) fail(p, "expected 1"); }; }
const slug = re(/^[a-z0-9][a-z0-9-]{0,63}$/);

export const CHECKS: Record<string, Check> = {
  "planted.json": obj({ ...meta, checkers: arr(str), bugs: arr(obj({ id: str, description: str, results: dict(literal("detected", "missed", "not-run")) })) }),
  "bench.json": obj({ ...meta, machine: str, rows: arr(obj({ checker: str, workload: str, ops: nonNegInt, seconds: nullable(num), ops_per_sec: nullable(num) })) }),
  "enumeration.json": obj({ ...meta, bounds: arr(obj({ name: str, value: num })), families: arr(obj({ family: str, histories: nonNegInt, oracle_inconsistent: nonNegInt, reported: nonNegInt, false_positives: nonNegInt, completeness: nullable(rate) })) }),
  "elle.json": obj({ ...meta, rows: arr(obj({ family: str, histories: nonNegInt, agree: nonNegInt, anomaly_only: nonNegInt, elle_only: nonNegInt })) }),
  "matrix.json": obj({ ...meta, targets: arr(obj({ id: str, label: str, hosted: bool })), classes: arr(str), faults: arr(obj({ id: str, label: str })), cells: arr(obj({ target: str, class: str, fault: str, status: literal("detected", "not-detected", "not-run", "not-applicable"), runs: nullable(nonNegInt) })) }),
  "scenarios/index.json": obj({ ...meta, scenarios: arr(obj({ id: slug, title: str, summary: str, file: re(/^[a-z0-9][a-z0-9-]{0,63}\.json$/) })) }),
};

/** Shape of one scenario file (the report is checked for its top-level fields). */
export const scenarioCheck: Check = obj({
  ...meta, id: slug, title: str, description: str, history: str,
  report: obj({ v: num, models: arr(anyObj), anomalies: arr(anyObj), timings: arr(anyObj), counts: anyObj, budget_exhausted: bool }),
  anomaly: nullable(nonNegInt),
});

/** Validate every data file present; returns the files checked. */
export function validateAll(dir = rel("web/public/data")): string[] {
  const done: string[] = [];
  for (const [name, check] of Object.entries(CHECKS)) {
    const v = readObj(`${dir}/${name}`);
    if (v === null) continue;
    check(v, name);
    done.push(name);
  }
  let files: string[] = [];
  try { files = readdirSync(`${dir}/scenarios`); } catch { files = []; }
  for (const f of files.filter((x) => x.endsWith(".json") && x !== "index.json")) {
    scenarioCheck(readObj(`${dir}/scenarios/${f}`), `scenarios/${f}`);
    done.push(`scenarios/${f}`);
  }
  return done;
}
