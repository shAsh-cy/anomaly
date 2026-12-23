// Regenerate the evidence strip in README.md between the markers
// <!-- evidence:begin --> and <!-- evidence:end -->, from evidence/.
// Every number is read from, or summed over, an evidence file.
import { readFileSync, writeFileSync } from "node:fs";
import { benchRows } from "./benchmarks.ts";
import { readObj, rel, type Json, type Obj } from "./lib.ts";

const BEGIN = "<!-- evidence:begin -->";
const END = "<!-- evidence:end -->";

function obj(v: Json | undefined, what: string): Obj {
  if (typeof v !== "object" || v === null || Array.isArray(v)) throw new Error(`${what}: not an object`);
  return v;
}
function arr(v: Json | undefined, what: string): Json[] {
  if (!Array.isArray(v)) throw new Error(`${what}: not an array`);
  return v;
}
function num(v: Json | undefined, what: string): number {
  if (typeof v !== "number") throw new Error(`${what}: not a number`);
  return v;
}
function must(path: string): Obj {
  const o = readObj(rel(path));
  if (o === null) throw new Error(`${path}: missing`);
  return o;
}
const fmt = (n: number): string => n.toLocaleString("en-US");

/** Soundness: histories and violations over every enumeration file. */
function soundness(): string {
  let histories = 0;
  let violations = 0;
  for (const set of ["tiny", "deletes", "small", "wide", "random"]) {
    const e = must(`evidence/enumeration/${set}.json`);
    histories += num(e["histories"], `${set}.histories`);
    violations += num(e["violations"], `${set}.violations`);
  }
  return `- C1 soundness: ${fmt(violations)} violations against the brute-force oracle over ${fmt(histories)} enumerated and random histories ([ENUMERATION](docs/theory/ENUMERATION.md)).`;
}

/** Planted bugs: bugs detected at the claimed model, and control false positives. */
function planted(): string {
  const p = must("evidence/planted/results.json");
  const bugs = arr(p["bugs"], "bugs");
  let anomaly = 0;
  let adya = 0;
  for (const b of bugs) {
    const fams = arr(obj(b, "bug")["by_family"], "by_family");
    const hit = (c: string): boolean =>
      fams.some((f) => num(obj(obj(obj(f, "family")["checkers"], "checkers")[c], c)["detected"], "detected") > 0);
    if (hit("anomaly")) anomaly += 1;
    if (hit("adya")) adya += 1;
  }
  const fp = obj(p["false_positives"], "false_positives");
  return `- C2 planted bugs: Anomaly detects ${anomaly} of ${bugs.length} at least once, adya ${adya} of ${bugs.length}; false positives in unmutated controls: Anomaly ${fmt(num(fp["anomaly"], "fp.anomaly"))}, adya ${fmt(num(fp["adya"], "fp.adya"))} ([PLANTED_BUGS](docs/PLANTED_BUGS.md)).`;
}

/** C2 headline on local PostgreSQL REPEATABLE READ. */
function headline(): string {
  const c = must("evidence/c2/results.json");
  let runs = 0;
  let head = 0;
  let serClaimed = 0;
  for (const cell of arr(c["table"], "table")) {
    const o = obj(cell, "cell");
    const counts = obj(o["counts"], "counts");
    if (o["level"] === "rr") {
      runs += num(o["runs"], "runs");
      head += num(counts["headline"], "headline");
    }
    if (o["level"] === "ser") serClaimed += num(counts["anomaly_claimed"], "anomaly_claimed");
  }
  return `- C2 local PostgreSQL: at REPEATABLE READ, Anomaly reports a predicate G2 that adya does not see in ${head} of ${runs} runs; ${serClaimed} reports at SERIALIZABLE ([FIELD_STUDY](docs/FIELD_STUDY.md)).`;
}

/** C3: family D at the largest size, Anomaly against adya. */
function scale(): string {
  const d = benchRows().filter((r) => r["family"] === "d");
  const row = obj(d.sort((p, q) => num(q["size"], "size") - num(p["size"], "size"))[0], "largest family D row");
  const med = (k: string): number => num(obj(row[k], k)["median"], `${k}.median`);
  const ops = num(row["ops"], "ops");
  const pred = predicateScale();
  return `- C3 scale: ${fmt(ops)} operations (family D, items only) take ${med("total_seconds").toFixed(1)} s to read and check against eight models, ${med("total_over_floor").toFixed(2)} times the parse floor (median, loaded host); adya takes ${med("adya_seconds").toFixed(1)} s on the same history. On families A and C at ${fmt(pred.ops)} operations the whole check takes at most ${pred.total.toFixed(2)} times the parse floor and the predicate stage at most ${pred.predicate.toFixed(2)} times ([BENCHMARKS](docs/BENCHMARKS.md)).`;
}

/** The largest predicate-family size in bench.json and the worst ratios there. */
function predicateScale(): { ops: number; total: number; predicate: number } {
  const b = must("evidence/bench/bench.json");
  const rows = arr(b["rows"], "rows").map((r) => obj(r, "row"));
  const pred = rows.filter((r) => r["family"] === "a" || r["family"] === "c");
  const size = Math.max(...pred.map((r) => num(r["size"], "size")));
  const top = pred.filter((r) => r["size"] === size);
  const med = (r: ReturnType<typeof obj>, k: string): number => num(obj(r[k], k)["median"], `${k}.median`);
  return {
    ops: Math.min(...top.map((r) => num(r["ops"], "ops"))),
    total: Math.max(...top.map((r) => med(r, "total_over_floor"))),
    predicate: Math.max(...top.map((r) => med(r, "predicate_over_floor"))),
  };
}

/** The generated strip, one line per claim. */
export function strip(): string {
  return [BEGIN, soundness(), planted(), headline(), scale(), END].join("\n");
}

/** Rewrite README.md, or with check only report whether it is current. */
export function readme(check = false): string[] {
  const path = rel("README.md");
  const text = readFileSync(path, "utf8");
  const a = text.indexOf(BEGIN);
  const z = text.indexOf(END);
  if (a < 0 || z < a) throw new Error("README.md: evidence markers missing");
  const next = text.slice(0, a) + strip() + text.slice(z + END.length);
  if (check) {
    if (next !== text) throw new Error("README.md evidence strip is out of date: run node scripts/gen/all.ts");
    return ["current: README.md"];
  }
  writeFileSync(path, next);
  return ["wrote: README.md"];
}
