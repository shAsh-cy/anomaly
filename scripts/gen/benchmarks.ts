// docs/BENCHMARKS.md from evidence/bench/bench.json (claim C3) and, for the
// Browser section, evidence/ui/perf.json.
import { browserSection } from "./browser.ts";
import { type Json, type Obj, a, n, o, readObj, rel, s, table, writeText } from "./lib.ts";

const SELF = "node scripts/gen/all.ts";

/** "median (min to max)" of a stats object, scaled and fixed. */
function stat(v: Json | undefined, scale: number, digits: number): string {
  const x = o(v);
  const med = n(x["median"]);
  if (med === null) return "-";
  const f = (k: string): string => ((n(x[k]) ?? 0) * scale).toFixed(digits);
  return `${(med * scale).toFixed(digits)} (${f("min")} to ${f("max")})`;
}

function med(v: Json | undefined): number | null {
  return n(o(v)["median"]);
}

/** Exponent k in cost ~ ops^k between consecutive sizes of one family. */
function growth(rows: Obj[], key: string): string[][] {
  const out: string[][] = [];
  for (const fam of ["a", "c", "d"]) {
    const fr = rows.filter((r) => s(r["family"]) === fam).sort((p, q) => (n(p["ops"]) ?? 0) - (n(q["ops"]) ?? 0));
    for (let i = 1; i < fr.length; i++) {
      const [p, q] = [fr[i - 1], fr[i]];
      if (p === undefined || q === undefined) continue;
      const [t0, t1] = [med(p[key]), med(q[key])];
      const [n0, n1] = [n(p["ops"]) ?? 0, n(q["ops"]) ?? 0];
      const k = t0 === null || t1 === null || t0 <= 0 || n0 <= 0 ? null : Math.log(t1 / t0) / Math.log(n1 / n0);
      out.push([fam.toUpperCase(), `${String(n0)} to ${String(n1)}`, k === null ? "-" : k.toFixed(2)]);
    }
  }
  return out;
}

/** Family and size pairs absent from the evidence, with the reason. */
function notMeasured(rows: Obj[]): string {
  const sizes = [...new Set(rows.map((x) => n(x["size"]) ?? 0))].sort((p, q) => p - q);
  const missing: string[] = [];
  for (const size of sizes) {
    for (const fam of ["a", "c"]) {
      if (!rows.some((x) => s(x["family"]) === fam && n(x["size"]) === size)) missing.push(`${fam.toUpperCase()} at ${String(size)}`);
    }
  }
  if (missing.length === 0) return "Nothing.\n";
  return (
    `${missing.join(", ")}: not run. The aggregate results in family A and C histories grow quadratically with the history length: every aggregate is a sum of distinct powers of two, one per row created so far (\`wbit\`), written as a decimal string, so the digits of each sum grow with the number of rows ever inserted. ` +
    "Measured by hand on the files above with `grep -o '\"func\":\"sum\",\"out\":\"[0-9]*\"' bench/data/a-N.jsonl | awk '{t += length($0) - 20} END {print t}'`: the sum results total 588, 52,042 and 5,038,575 digits in family A at 1,000, 10,000 and 100,000 operations, a factor of about 100 for each factor of 10 (family C: 547, 51,565 and 5,173,029), while the rest of the file grows linearly. " +
    "Extrapolated, a 1,000,000-operation family A history holds about 500 MB of sum digits; generating it had not finished after 7 minutes, so it was stopped. This is a property of the workload encoding, not of the checker; part of the predicate-stage growth above may come from the same sums.\n"
  );
}

/** Generate docs/BENCHMARKS.md. */
export function benchmarks(): string[] {
  const r = readObj(rel("evidence/bench/bench.json"));
  if (r === null) return ["evidence/bench/bench.json missing: BENCHMARKS.md not written"];
  const big = readObj(rel("evidence/bench/bench-1m.json"));
  const rows = [...a(r["rows"]), ...(big === null ? [] : a(big["rows"]))].map(o);
  const main = rows.map((x) => [
    s(x["family"]).toUpperCase(),
    String(n(x["ops"]) ?? 0),
    stat(x["floor_seconds"], 1, 3),
    stat(x["total_seconds"], 1, 3),
    stat(x["total_over_floor"], 1, 2),
    stat(x["predicate_over_floor"], 1, 2),
    stat(x["peak_bytes_per_op"], 1, 0),
  ]);
  const item = rows
    .filter((x) => s(x["family"]) === "d")
    .map((x) => {
      const ad = o(x["adya_seconds"]);
      const unf = n(x["adya_unfinished"]) ?? 0;
      const total = med(x["total_seconds"]);
      const am = n(ad["median"]);
      const runs = n(ad["n"]) ?? 0;
      return [
        String(n(x["ops"]) ?? 0),
        stat(x["total_seconds"], 1, 3),
        stat(x["item_seconds"], 1, 3),
        runs === 0 ? `not finished in ${String(n(r["adya_timeout_seconds"]) ?? 0)} s` : stat(ad, 1, 3),
        String(unf),
        am === null || total === null || total <= 0 ? "-" : (am / total).toFixed(2),
        "not run",
      ];
    });
  const stages = rows.map((x) => {
    const runs = a(x["runs"]).map(o);
    const names = ["parse", "version-order", "item-edges", "predicate-edges", "order-edges", "scc", "witness"];
    const cells = names.map((st) => {
      const v = runs.map((ru) => n(o(ru["stages"])[st]) ?? 0).sort((p, q) => p - q);
      const m = v[Math.floor((v.length - 1) / 2)];
      return m === undefined ? "-" : m.toFixed(3);
    });
    return [s(x["family"]).toUpperCase(), String(n(x["ops"]) ?? 0), ...cells];
  });
  const loads = rows.map((x) => [s(x["family"]).toUpperCase(), String(n(x["ops"]) ?? 0), a(x["load_average"]).map(s).join("; ")]);
  const failures = rows.flatMap((x) => a(x["failures"]).map((f) => `- ${s(x["family"]).toUpperCase()} ${String(n(x["ops"]) ?? 0)}: ${s(f)}`));
  const md = [
    "# Benchmarks (claim C3)\n",
    `Generated by \`${SELF}\` from \`evidence/bench/bench.json\`, written by \`${s(r["generated_by"])}\`` +
      (big === null
        ? ". No 1,000,000-operation file (`evidence/bench/bench-1m.json`) was found, so that size is not reported."
        : `, and \`evidence/bench/bench-1m.json\`, written by \`${s(big["generated_by"])}\``) +
      ". Do not edit by hand.\n",
    `Machine: ${s(r["machine"])}. The host was shared with other workloads during every run (load averages below), so absolute times are noisy and only the ratios measured inside one run are meaningful.\n`,
    "## Method\n",
    "- Histories: serial executions of the generated workload of families A (rows, predicates, aggregates), C (predicate reads, inserts, deletes) and D (list append, items only), seed 1, written once to `bench/data/` (not committed; `crates/anomaly-cli/src/serial.rs`). Outside family D, deletes keep at most 32 live rows per table so that predicate results stay bounded. The sizes are operations (invocations plus completions); families A and C have a few more than the nominal size because of the delete transactions.",
    "- Each measurement runs `anomaly bench-child <file>` in a fresh process: it reads and parses the file, checks it against all eight models with no budget, and reports per-stage time and peak resident memory (`VmHWM`).",
    "- Floor: reading the file plus the parse stage (parse and intern), the cost of looking at every operation once. Every other cost is given as a multiple of this floor.",
    "- Predicate cost: the predicate-edges stage. Item cost: the item-edges stage.",
    "- adya: `adya check --model list-append -c serializable` on the item projection of the same family D history, timed as a process, with a timeout.",
    "- Every number is the median over the runs, with the minimum and maximum in brackets.\n",
    "## Anomaly against the floor\n",
    table(["Family", "Ops", "Floor s", "Anomaly total s", "Total / floor", "Predicate / floor", "Peak bytes per op"], main),
    "\n## Item checking against adya (family D)\n",
    table(["Ops", "Anomaly total s", "Item-edges stage s", "adya s", "adya unfinished runs", "adya / Anomaly", "Elle"], item),
    "\nElle was not run (elle-cli not installed; `docs/ORACLES.md`).\n",
    "## Growth\n",
    "Exponent k with time proportional to ops^k between consecutive sizes (median times). k near 1 is linear.\n",
    "Total check time:\n",
    table(["Family", "Ops", "k"], growth(rows, "total_seconds")),
    "\nPredicate stage:\n",
    table(["Family", "Ops", "k"], growth(rows.filter((x) => s(x["family"]) !== "d"), "predicate_seconds")),
    "\n## Stage breakdown (median seconds)\n",
    table(["Family", "Ops", "parse", "version-order", "item-edges", "predicate-edges", "order-edges", "scc", "witness"], stages),
    "\n## Load average at the start of each run\n",
    table(["Family", "Ops", "1, 5 and 15 minute load averages"], loads),
    "\n## Not measured\n",
    notMeasured(rows),
    "\n## Failed runs\n",
    failures.length === 0 ? "None.\n" : failures.join("\n") + "\n",
    browserSection(),
  ].join("\n");
  writeText(rel("docs/BENCHMARKS.md"), md);
  return ["docs/BENCHMARKS.md"];
}
