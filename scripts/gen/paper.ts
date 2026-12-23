// Fill the numbers in docs/paper/draft.md from evidence/. A number is
// written as <!--n:key-->value<!--/n-->; the generator replaces value with
// the current figure for key and fails on an unknown key.
import { readFileSync, writeFileSync } from "node:fs";
import { readObj, rel, type Json, type Obj } from "./lib.ts";

function o(v: Json | undefined, w: string): Obj {
  if (typeof v !== "object" || v === null || Array.isArray(v)) throw new Error(`${w}: not an object`);
  return v;
}
function a(v: Json | undefined, w: string): Json[] {
  if (!Array.isArray(v)) throw new Error(`${w}: not an array`);
  return v;
}
function n(v: Json | undefined, w: string): number {
  if (typeof v !== "number") throw new Error(`${w}: not a number`);
  return v;
}
function must(path: string): Obj {
  const x = readObj(rel(path));
  if (x === null) throw new Error(`${path}: missing`);
  return x;
}
function text(v: Json | undefined, w: string): string {
  if (typeof v === "string") return v;
  if (typeof v === "number") return String(v);
  throw new Error(`${w}: not a string or number`);
}
const int = (x: number): string => x.toLocaleString("en-US");
const pct = (x: number): string => `${(100 * x).toFixed(1)}%`;

/** Enumeration figures per set. */
function enumeration(out: Map<string, string>): void {
  let total = 0;
  let viol = 0;
  for (const set of ["tiny", "deletes", "small", "wide", "random"]) {
    const e = must(`evidence/enumeration/${set}.json`);
    total += n(e["histories"], "histories");
    viol += n(e["violations"], "violations");
    out.set(`enum.${set}.histories`, int(n(e["histories"], "histories")));
    const fams = a(e["families"], "families").map((f) => o(f, "family"));
    let rep = 0;
    let inc = 0;
    for (const f of fams) {
      rep += n(f["reported"], "reported");
      inc += n(f["oracle_inconsistent"], "oracle_inconsistent");
    }
    out.set(`enum.${set}.completeness`, pct(inc === 0 ? 1 : rep / inc));
  }
  out.set("enum.total", int(total));
  out.set("enum.violations", int(viol));
}

/** Planted-bug figures: per bug detection by each checker, controls. */
function planted(out: Map<string, string>): void {
  const p = must("evidence/planted/results.json");
  let anomalyOnly = 0;
  for (const b of a(p["bugs"], "bugs")) {
    const bug = o(b, "bug");
    let det = { anomaly: 0, adya: 0, runs: 0 };
    for (const f of a(bug["by_family"], "by_family")) {
      const c = o(o(f, "f")["checkers"], "checkers");
      det = {
        anomaly: det.anomaly + n(o(c["anomaly"], "anomaly")["detected"], "d"),
        adya: det.adya + n(o(c["adya"], "adya")["detected"], "d"),
        runs: det.runs + n(o(c["anomaly"], "anomaly")["runs"], "r"),
      };
    }
    const id = text(bug["bug"], "bug");
    out.set(`plant.${id}.anomaly`, `${det.anomaly}/${det.runs}`);
    out.set(`plant.${id}.adya`, `${det.adya}/${det.runs}`);
    if (det.anomaly > 0 && det.adya === 0) anomalyOnly += 1;
  }
  out.set("plant.anomaly_only_bugs", int(anomalyOnly));
  const fp = o(p["false_positives"], "false_positives");
  out.set("plant.fp.anomaly", int(n(fp["anomaly"], "fp")));
  out.set("plant.fp.adya", int(n(fp["adya"], "fp")));
}

/** C2 on local PostgreSQL, summed per level. */
function c2(out: Map<string, string>): void {
  const c = must("evidence/c2/results.json");
  const sums = new Map<string, { runs: number; anomaly: number; adya: number; head: number; claimed: number }>();
  for (const cell of a(c["table"], "table")) {
    const x = o(cell, "cell");
    const k = text(x["level"], "level");
    const s = sums.get(k) ?? { runs: 0, anomaly: 0, adya: 0, head: 0, claimed: 0 };
    const cn = o(x["counts"], "counts");
    s.runs += n(x["runs"], "runs");
    s.anomaly += n(cn["anomaly_serializable"], "as");
    s.adya += n(cn["adya_serializable"], "ds");
    s.head += n(cn["headline"], "h");
    s.claimed += n(cn["anomaly_claimed"], "ac") + n(cn["adya_claimed"], "dc");
    sums.set(k, s);
  }
  for (const [k, s] of sums) {
    out.set(`c2.${k}.runs`, int(s.runs));
    out.set(`c2.${k}.anomaly_ser`, int(s.anomaly));
    out.set(`c2.${k}.adya_ser`, int(s.adya));
    out.set(`c2.${k}.headline`, int(s.head));
    out.set(`c2.${k}.claimed`, int(s.claimed));
  }
}

/** Differential agreement. */
function differential(out: Map<string, string>): void {
  const d = must("evidence/differential/results.json");
  let agree = 0;
  let elleAgree = 0;
  let total = 0;
  for (const r of a(d["rows"], "rows")) {
    const x = o(r, "row");
    agree += n(o(x["adya"], "adya")["agree"], "agree");
    elleAgree += n(o(x["elle"], "elle")["agree"], "agree");
    total += n(x["histories"], "histories");
  }
  out.set("diff.agree", int(agree));
  out.set("diff.elle_agree", int(elleAgree));
  out.set("diff.total", int(total));
  out.set("diff.disagreements", int(a(d["disagreements"], "disagreements").length));
}

/** Benchmarks: total and predicate multiples of the floor, adya. */
function bench(out: Map<string, string>): void {
  const rows = [
    ...a(must("evidence/bench/bench.json")["rows"], "rows"),
    ...a(must("evidence/bench/bench-1m.json")["rows"], "rows"),
  ].map((r) => o(r, "row"));
  for (const r of rows) {
    const k = `bench.${text(r["family"], "family")}.${text(r["size"], "size")}`;
    const med = (f: string): number => n(o(r[f], f)["median"], f);
    out.set(`${k}.total_over_floor`, med("total_over_floor").toFixed(2));
    out.set(`${k}.predicate_over_floor`, med("predicate_over_floor").toFixed(2));
    out.set(`${k}.total_s`, med("total_seconds").toFixed(2));
    if (r["adya_seconds"] !== undefined && r["adya_seconds"] !== null) {
      out.set(`${k}.adya_s`, med("adya_seconds").toFixed(2));
      out.set(`${k}.adya_ratio`, (med("adya_seconds") / med("total_seconds")).toFixed(2));
    }
  }
}

/** Every figure the draft may cite. */
export function figures(): Map<string, string> {
  const out = new Map<string, string>();
  enumeration(out);
  planted(out);
  c2(out);
  differential(out);
  bench(out);
  return out;
}

/** Rewrite docs/paper/draft.md, or with check fail if it is stale. */
export function paper(check = false): string[] {
  const path = rel("docs", "paper", "draft.md");
  const text = readFileSync(path, "utf8");
  const f = figures();
  const next = text.replace(/<!--n:([a-z0-9_.]+)-->(.*?)<!--\/n-->/gi, (_m, key: string) => {
    const v = f.get(key);
    if (v === undefined) throw new Error(`docs/paper/draft.md: unknown figure ${key}`);
    return `<!--n:${key}-->${v}<!--/n-->`;
  });
  if (check) {
    if (next !== text) throw new Error("docs/paper/draft.md is out of date: run node scripts/gen/all.ts");
    return ["current: docs/paper/draft.md"];
  }
  writeFileSync(path, next);
  return ["wrote: docs/paper/draft.md"];
}
