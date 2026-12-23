// docs/BENCHMARKS.md from evidence/bench/bench.json (claim C3, written by
// `anomaly bench`, ADR 0031) and, for the Browser section,
// evidence/ui/perf.json. An older evidence/bench/bench-1m.json is read
// too when present.
import { browserSection } from "./browser.ts";
import { type Json, type Obj, a, n, o, readObj, rel, s, table, writeText } from "./lib.ts";

const SELF = "node scripts/gen/all.ts";
const GIB = 1024 ** 3;

/** Every row of the bench evidence, smallest size first per file. */
export function benchRows(): Obj[] {
  const main = readObj(rel("evidence/bench/bench.json"));
  const big = readObj(rel("evidence/bench/bench-1m.json"));
  return [...a(main?.["rows"]), ...a(big?.["rows"])].map(o);
}

/** Median, minimum and maximum of a stats object. */
export type Range = { median: number; min: number; max: number; n: number };

/** A stats object as a range, or null when there were no completed runs. */
export function range(v: Json | undefined): Range | null {
  const x = o(v);
  const [median, min, max] = [n(x["median"]), n(x["min"]), n(x["max"])];
  if (median === null || min === null || max === null) return null;
  return { median, min, max, n: n(x["n"]) ?? 1 };
}

/** Completed runs needed on both sides before a comparison names a faster tool. */
export const MIN_RUNS = 3;

/**
 * Compare Anomaly with another tool. A difference is presented as a win
 * only when both have at least MIN_RUNS completed runs and their min-max
 * ranges do not overlap; otherwise it is "within noise".
 */
export function compare(anomaly: Range | null, other: Range | null, name: string): string {
  if (anomaly === null || other === null) return "-";
  if (anomaly.n < MIN_RUNS || other.n < MIN_RUNS) return `too few runs (fewer than ${String(MIN_RUNS)})`;
  if (anomaly.min <= other.max && other.min <= anomaly.max) return "within noise";
  return other.median > anomaly.median
    ? `Anomaly faster (${name} / Anomaly ${(other.median / anomaly.median).toFixed(2)})`
    : `${name} faster (Anomaly / ${name} ${(anomaly.median / other.median).toFixed(2)})`;
}

/** "median (min to max)" of a stats object, scaled and fixed. */
function stat(v: Json | undefined, scale: number, digits: number): string {
  const r = range(v);
  if (r === null) return "-";
  const f = (x: number): string => (x * scale).toFixed(digits);
  return `${f(r.median)} (${f(r.min)} to ${f(r.max)})`;
}

/** "min to max" of numbers, or a placeholder. */
function span(xs: number[], scale: number, digits: number): string {
  if (xs.length === 0) return "not recorded";
  const f = (x: number): string => (x * scale).toFixed(digits);
  return `${f(Math.min(...xs))} to ${f(Math.max(...xs))}`;
}

const label = (x: Obj): string => `${s(x["family"]).toUpperCase()} ${String(n(x["ops"]) ?? 0)}`;
const anomalyRuns = (x: Obj): Obj[] => a(x["anomaly_runs"] ?? x["runs"]).map(o);

/** Exponent k in cost ~ ops^k between consecutive sizes of one family. */
function growth(rows: Obj[], key: string): string[][] {
  const out: string[][] = [];
  for (const fam of ["a", "c", "d"]) {
    const fr = rows.filter((r) => s(r["family"]) === fam).sort((p, q) => (n(p["ops"]) ?? 0) - (n(q["ops"]) ?? 0));
    for (let i = 1; i < fr.length; i++) {
      const [p, q] = [fr[i - 1], fr[i]];
      if (p === undefined || q === undefined) continue;
      const [t0, t1] = [range(p[key])?.median ?? null, range(q[key])?.median ?? null];
      const [n0, n1] = [n(p["ops"]) ?? 0, n(q["ops"]) ?? 0];
      const k = t0 === null || t1 === null || t0 <= 0 || n0 <= 0 ? null : Math.log(t1 / t0) / Math.log(n1 / n0);
      out.push([fam.toUpperCase(), `${String(n0)} to ${String(n1)}`, k === null ? "-" : k.toFixed(2)]);
    }
  }
  return out;
}

/** Anomaly against the floor, one line per family and size. */
function mainTable(rows: Obj[]): string {
  const body = rows.map((x) => [
    s(x["family"]).toUpperCase(),
    String(n(x["ops"]) ?? 0),
    n(x["file_bytes"]) === null ? "-" : ((n(x["file_bytes"]) ?? 0) / 1e6).toFixed(1),
    stat(x["floor_seconds"], 1, 3),
    stat(x["total_seconds"], 1, 3),
    stat(x["total_over_floor"], 1, 2),
    stat(x["item_seconds"], 1, 3),
    stat(x["predicate_seconds"], 1, 3),
    stat(x["predicate_over_floor"], 1, 2),
    stat(x["peak_bytes"], 1 / 1e6, 0),
    stat(x["peak_bytes_per_op"], 1, 0),
  ]);
  const head = ["Family", "Ops", "File MB", "Floor s", "Anomaly total s", "Total / floor", "Item-edges s", "Predicate-edges s", "Predicate / floor", "Peak MB", "Peak bytes per op"];
  return table(head, body);
}

/** Anomaly, adya and Elle on family D. */
function toolTable(rows: Obj[]): string {
  const body = rows
    .filter((x) => s(x["family"]) === "d")
    .map((x) => {
      const an = range(x["total_seconds"]);
      const cell = (tool: string): string => {
        const runs = a(x[`${tool}_runs`]).map(o);
        if (runs.length === 0) return range(x[`${tool}_seconds`]) === null ? s(x[`${tool}_note`]) || "not run" : stat(x[`${tool}_seconds`], 1, 3);
        const bad = runs.filter((r) => s(r["status"]) !== "ok").map((r) => s(r["status"]));
        const r = stat(x[`${tool}_seconds`], 1, 3);
        return bad.length === 0 ? r : `${r}; ${[...new Set(bad)].map((b) => `${String(bad.filter((y) => y === b).length)} ${b}`).join(", ")}`;
      };
      return [
        String(n(x["ops"]) ?? 0),
        stat(x["total_seconds"], 1, 3),
        cell("adya"),
        compare(an, range(x["adya_seconds"]), "adya"),
        cell("elle"),
        compare(an, range(x["elle_seconds"]), "Elle"),
      ];
    });
  return table(["Ops", "Anomaly s", "adya s", "Anomaly against adya", "Elle s", "Anomaly against Elle"], body);
}

/** Every stage `anomaly-core` reported, median (min to max) seconds. */
function stageTable(rows: Obj[]): string {
  const names: string[] = [];
  for (const x of rows) for (const st of a(x["stage_order"]).map(s)) if (!names.includes(st)) names.push(st);
  if (names.length === 0) return "No stage timings recorded.\n";
  const body = rows.map((x) => [s(x["family"]).toUpperCase(), String(n(x["ops"]) ?? 0), ...names.map((st) => stat(o(x["stages"])[st], 1, 3))]);
  return table(["Family", "Ops", ...names], body);
}

/** Load, CPUs and memory recorded with each run, per family, size and tool. */
function hostTable(rows: Obj[]): string {
  const body: string[][] = [];
  for (const x of rows) {
    for (const [tool, runs] of [["anomaly", anomalyRuns(x)], ["adya", a(x["adya_runs"]).map(o)], ["elle", a(x["elle_runs"]).map(o)]] as const) {
      if (runs.length === 0) continue;
      const h = runs.map((r) => o(r["host"]));
      const nums = (k: string): number[] => h.map((y) => n(y[k])).filter((v): v is number => v !== null);
      const done = runs.filter((r) => s(r["status"]) === "ok").length;
      body.push([label(x), tool, `${String(done)} of ${String(runs.length)}`, span(nums("load1_start"), 1, 2), span(nums("load1_end"), 1, 2), span(nums("cpus"), 1, 0), span(nums("mem_total_bytes"), 1 / GIB, 1), span(nums("mem_available_bytes"), 1 / GIB, 1)]);
    }
  }
  return table(["Family and ops", "Tool", "Completed runs", "1-min load at start", "1-min load at end", "CPUs", "Memory GiB", "Available GiB"], body);
}

/** Runs that did not complete, with the reason. */
function unfinished(rows: Obj[]): string {
  const lines: string[] = [];
  for (const x of rows) {
    for (const [tool, runs] of [["Anomaly", anomalyRuns(x)], ["adya", a(x["adya_runs"]).map(o)], ["Elle", a(x["elle_runs"]).map(o)]] as const) {
      runs.forEach((r, i) => {
        const st = s(r["status"]);
        if (st === "ok" || st === "") return;
        const why = s(r["reason"]) || (n(r["seconds"]) === null ? "" : `after ${(n(r["seconds"]) ?? 0).toFixed(0)} s`);
        lines.push(`- ${label(x)}, ${tool} run ${String(i + 1)}: ${st}${why === "" ? "" : `, ${why}`}`);
      });
    }
    for (const f of a(x["failures"])) lines.push(`- ${label(x)}: ${s(f)}`);
  }
  return lines.length === 0 ? "None.\n" : lines.join("\n") + "\n";
}

/** Family and size pairs absent from the evidence. */
function notMeasured(r: Obj, rows: Obj[]): string {
  const sizes = [...new Set([...rows.map((x) => n(x["size"]) ?? 0), 1_000_000])].sort((p, q) => p - q);
  const missing: string[] = [];
  for (const size of sizes) {
    for (const fam of ["a", "c", "d"]) {
      if (!rows.some((x) => s(x["family"]) === fam && n(x["size"]) === size)) missing.push(`${fam.toUpperCase()} at ${String(size)}`);
    }
  }
  const smoke = r["smoke"] === true ? "The file is a smoke run (`--smoke`): the guard was off and the sizes are small. It is not a measurement.\n\n" : "";
  return smoke + (missing.length === 0 ? "Nothing.\n" : `${missing.join(", ")}: not in the evidence file.\n`);
}

function header(r: Obj, big: Obj | null): string[] {
  const g = o(r["guard"]);
  const guard =
    r["guard"] === undefined
      ? "These results predate the quiet-host guard: no load threshold was applied, and the host was shared with other workloads, so absolute times are noisy."
      : g["enabled"] === true
        ? `Quiet-host guard: before every run the 1-minute load average had to be below ${String(n(g["max_load"]) ?? 0)}, waiting up to ${String(n(g["max_wait_seconds"]) ?? 0)} s; otherwise the run was aborted and is listed below with the load seen.`
        : "Smoke run: the quiet-host guard was off, so these times say nothing about speed.";
  return [
    "# Benchmarks (claim C3)\n",
    `Generated by \`${SELF}\` from \`evidence/bench/bench.json\`, written by \`${s(r["generated_by"])}\`` +
      (big === null ? "" : `, and \`evidence/bench/bench-1m.json\`, written by \`${s(big["generated_by"])}\``) +
      ". Do not edit by hand.\n",
    `Machine: ${s(r["machine"])}. ${guard} The load average, CPU count and memory recorded with every run are in the host table below.\n`,
  ];
}

const METHOD = [
  "## Method\n",
  "- Histories: serial executions of the generated workload of families A (rows, predicates, aggregates), C (predicate reads, inserts, deletes) and D (list append, items only), seed 1, written once to the data directory (not committed; `crates/anomaly-cli/src/serial.rs`). Aggregate weights are powers of two within one group of at most 63 rows (ADR 0013), so every sum is a 64-bit integer. Outside family D, a delete transaction removes the oldest rows whenever a table holds more than 32 live rows (`LIVE_LIMIT`), so predicate results stay bounded and the history grows linearly with its length. The sizes are operations (invocations plus completions); families A and C have a few more than the nominal size because of the delete transactions.",
  "- Each Anomaly run is `anomaly bench-child <file>` in a fresh process: it reads and parses the file, checks it against all eight models with no budget, and reports every checker stage time and peak resident memory (`VmHWM`).",
  "- Floor: reading the file plus the parse stage (parse and intern), the cost of looking at every operation once. Item cost: the item-edges stage. Predicate cost: the predicate-edges stage.",
  "- adya: `adya check --model list-append -c serializable`; Elle: elle-cli in a JVM with a heap limit (`-Xmx`) that exits at the first out-of-memory error. Both run on the item projection of the same family D history, timed as processes with a timeout. After a timeout or out-of-memory end, the remaining runs of that tool are skipped and listed. Process times include start-up (for Elle, the JVM's). The Anomaly time compared is read plus check inside the child process.",
  "- Every number is the median over the completed runs, with the minimum and maximum in brackets.",
  `- Comparison rule (\`compare\` in \`scripts/gen/benchmarks.ts\`): one tool is called faster than another only when both have at least ${String(MIN_RUNS)} completed runs and their minimum-to-maximum ranges do not overlap. Overlapping ranges are reported as "within noise", never as a win.\n`,
].join("\n");

/** Generate docs/BENCHMARKS.md. */
export function benchmarks(): string[] {
  const r = readObj(rel("evidence/bench/bench.json"));
  if (r === null) return ["evidence/bench/bench.json missing: BENCHMARKS.md not written"];
  const big = readObj(rel("evidence/bench/bench-1m.json"));
  const rows = benchRows();
  const md = [
    ...header(r, big),
    METHOD,
    "## Anomaly against the floor\n",
    mainTable(rows),
    "\n## Family D: Anomaly, adya and Elle\n",
    toolTable(rows),
    "\n## Growth\n",
    "Exponent k with time proportional to ops^k between consecutive sizes (median times). k near 1 is linear.\n",
    "Total check time:\n",
    table(["Family", "Ops", "k"], growth(rows, "total_seconds")),
    "\nPredicate stage:\n",
    table(["Family", "Ops", "k"], growth(rows.filter((x) => s(x["family"]) !== "d"), "predicate_seconds")),
    "\n## Stage breakdown (median seconds, minimum to maximum)\n",
    stageTable(rows),
    "\n## Host during the runs\n",
    hostTable(rows),
    "\n## Not measured\n",
    notMeasured(r, rows),
    "\n## Aborted, failed and skipped runs\n",
    unfinished(rows),
    browserSection(),
  ].join("\n");
  writeText(rel("docs/BENCHMARKS.md"), md);
  return ["docs/BENCHMARKS.md"];
}
