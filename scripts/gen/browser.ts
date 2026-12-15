// The "Browser" section of docs/BENCHMARKS.md from evidence/ui/perf.json,
// written by `make bench-ui` (web/e2e/perf.bench.ts). The targets are the
// browser targets of the build specification; every measured value comes
// from the evidence file.
import { type Json, type Obj, a, n, o, readObj, rel, s, table } from "./lib.ts";

/** Warm WASM check time against native time, at most. */
const WASM_RATIO = 3;
/** WASM start-up (fetch, compile, instantiate) with 4x CPU throttling, milliseconds, median. */
const STARTUP_MS = 150;
/** First rendered scenario under 4x CPU throttling, milliseconds, median. */
const FIRST_RENDER_MS = 1000;
/** One frame at 60 frames per second, milliseconds, as the target states it. */
const FRAME_MS = 16.7;
/** Largest share of frames that may skip a 60 Hz refresh (over 25 ms) for the 60 fps target. */
const SKIPPED_SHARE = 0.01;
/** "Usable": median frame interval at most two refreshes (30 frames per second). */
const USABLE_FRAME_MS = 33.4;
/** Initial JavaScript, gzip bytes (90 KB, read as 90,000 bytes). */
const INITIAL_JS_GZIP = 90_000;

/** "median (min to max)" of a stats object. */
function stat(v: Json | undefined, digits: number, scale = 1): string {
  const x = o(v);
  const med = n(x["median"]);
  if (med === null) return "-";
  const f = (k: string): string => ((n(x[k]) ?? 0) * scale).toFixed(digits);
  return `${(med * scale).toFixed(digits)} (${f("min")} to ${f("max")})`;
}

function med(v: Json | undefined): number | null {
  return n(o(v)["median"]);
}

function bytes(v: number | null): string {
  return v === null ? "-" : v.toLocaleString("en-US");
}

function verdict(met: boolean | null): string {
  return met === null ? "not measured" : met ? "met" : "missed";
}

function ratio(num: number | null, den: number | null): number | null {
  return num === null || den === null || den <= 0 ? null : num / den;
}

interface CheckRows {
  rows: string[][];
  worstWarm: number | null;
  worstFirst: number | null;
}

function checkRows(p: Obj): CheckRows {
  let worstWarm: number | null = null;
  let worstFirst: number | null = null;
  const rows = a(p["wasm_checks"]).map(o).map((r) => {
    const nat = med(r["native_ms"]);
    const warm = ratio(med(r["warm_check_ms"]), nat);
    const first = ratio(med(r["first_check_ms"]), nat);
    if (warm !== null) worstWarm = Math.max(worstWarm ?? warm, warm);
    if (first !== null) worstFirst = Math.max(worstFirst ?? first, first);
    return [
      `\`${s(r["history"])}\``,
      String(n(r["ops"]) ?? 0),
      stat(r["native_ms"], 1),
      stat(r["first_check_ms"], 1),
      stat(r["warm_check_ms"], 1),
      first === null ? "-" : first.toFixed(2),
      warm === null ? "-" : warm.toFixed(2),
      verdict(warm === null ? null : warm <= WASM_RATIO),
    ];
  });
  return { rows, worstWarm, worstFirst };
}

/** Status of a frame-time row against a frame-time limit and, optionally, a skipped-frame share. */
function frameStatus(h: Obj, limitMs: number, skipped: number | null): boolean | null {
  const fps = med(h["median_fps"]);
  const share = med(h["share_over_25_ms"]);
  if (fps === null || share === null) return null;
  return 1000 / fps <= limitMs && (skipped === null || share <= skipped);
}

function overviewRows(p: Obj): Obj[] {
  return a(o(p["overview"])["histories"]).map(o);
}

function frameText(h: Obj): string {
  return `median ${stat(h["median_fps"], 1)} fps; frames over ${FRAME_MS} ms ${stat(h["share_over_16_7_ms"], 1, 100)}%, over 25 ms ${stat(h["share_over_25_ms"], 1, 100)}%`;
}

function summary(p: Obj, checks: CheckRows): string[][] {
  const st = o(p["wasm_startup"]);
  const startMain = med(o(st["main_thread"])["total_ms"]);
  const size = o(p["wasm_size"]);
  const fr = o(p["first_render"]);
  const frMed = med(fr["ms"]);
  const jsGzip = n(o(p["initial_js"])["gzip_bytes"]);
  const [small, big] = overviewRows(p);
  const rows = [
    [
      `WASM start-up (fetch, compile, instantiate) under ${STARTUP_MS} ms, 4x CPU throttling (median)`,
      `${stat(o(st["main_thread"])["total_ms"], 1)} ms on the throttled main thread; ${stat(o(st["worker"])["total_ms"], 1)} ms in the app's worker, which Chromium does not throttle`,
      verdict(startMain === null ? null : startMain <= STARTUP_MS),
    ],
    [
      "First WASM check after start-up, against native time",
      checks.worstFirst === null ? "-" : `largest median ratio ${checks.worstFirst.toFixed(2)}`,
      "no target of its own (the ratio target applies to warm checks)",
    ],
    [
      `Warm WASM check within ${WASM_RATIO} times native time on the same history`,
      checks.worstWarm === null ? "-" : `largest median ratio ${checks.worstWarm.toFixed(2)}`,
      verdict(checks.worstWarm === null ? null : checks.worstWarm <= WASM_RATIO),
    ],
    [
      "WASM size after wasm-opt, brotli",
      `${bytes(n(size["brotli_bytes"]))} bytes (${bytes(n(size["raw_bytes"]))} raw)`,
      "no numeric target recorded in this repository",
    ],
    [
      `First rendered demo scenario under ${(FIRST_RENDER_MS / 1000).toFixed(1)} s, 4x CPU throttling (median)`,
      `${stat(fr["ms"], 0)} ms`,
      verdict(frMed === null ? null : frMed < FIRST_RENDER_MS),
    ],
  ];
  if (small !== undefined) {
    rows.push([
      `Timeline at 60 frames per second while brushing, ${bytes(n(small["ops"]))} operations (median frame at most ${FRAME_MS} ms, at most ${SKIPPED_SHARE * 100}% of frames over 25 ms)`,
      frameText(small),
      verdict(frameStatus(small, FRAME_MS, SKIPPED_SHARE)),
    ]);
  }
  if (big !== undefined) {
    rows.push([
      `Timeline usable at ${bytes(n(big["ops"]))} operations (median frame at most ${USABLE_FRAME_MS} ms while brushing)`,
      `${frameText(big)}; history indexed in ${stat(big["load_ms"], 0)} ms`,
      verdict(frameStatus(big, USABLE_FRAME_MS, null)),
    ]);
  }
  rows.push([
    `Initial JavaScript under ${bytes(INITIAL_JS_GZIP)} bytes gzip, WASM excluded`,
    `${bytes(jsGzip)} bytes`,
    verdict(jsGzip === null ? null : jsGzip < INITIAL_JS_GZIP),
  ]);
  return rows;
}

function loads(p: Obj): string[][] {
  const runs = (v: Json | undefined): string => a(v).map((x) => s(o(x)["load_average"])).join("; ");
  return [
    ["WASM start-up", runs(o(p["wasm_startup"])["runs"])],
    ...a(p["wasm_checks"]).map(o).map((r) => [`WASM and native, \`${s(r["history"])}\``, runs(r["runs"])]),
    ["First rendered scenario", runs(o(p["first_render"])["runs"])],
    ...overviewRows(p).map((h) => [`Timeline, ${s(h["name"])}`, runs(h["runs"])]),
  ];
}

function failures(p: Obj): string[] {
  const list = (label: string, v: Json | undefined): string[] => a(v).map((f) => `- ${label}: ${s(f)}`);
  return [
    ...list("WASM start-up", o(p["wasm_startup"])["failures"]),
    ...a(p["wasm_checks"]).map(o).flatMap((r) => list(s(r["history"]), r["failures"])),
    ...list("first render", o(p["first_render"])["failures"]),
    ...overviewRows(p).flatMap((h) => list(`timeline, ${s(h["name"])}`, h["failures"])),
  ];
}

function startupText(p: Obj): string {
  const st = o(p["wasm_startup"]);
  const part = (k: string): string => {
    const x = o(st[k]);
    return `${stat(x["total_ms"], 1)} ms in total: ${stat(x["compile_ms"], 1)} ms fetch and compile, ${stat(x["instantiate_ms"], 1)} ms instantiate`;
  };
  return [
    `Measured: ${s(st["definition"])}, with \`Emulation.setCPUThrottlingRate\` ${String(n(st["cpu_throttling_rate"]) ?? 0)}. The app compiles the module once per page load in its checker worker, started when the browser is idle after the first render, and keeps the instance for every check; a cancelled check restarts the worker with the compiled module.\n`,
    table(
      ["Where", "Median (min to max)"],
      [
        ["Main thread of a throttled page (the same steps as the worker)", part("main_thread")],
        [`App worker (${s(st["worker_note"])})`, part("worker")],
      ],
    ),
  ].join("\n");
}

function overviewText(p: Obj): string {
  const ov = o(p["overview"]);
  const rows = overviewRows(p).map((h) => [
    s(h["name"]),
    s(h["page"]),
    stat(h["load_ms"], 0),
    stat(h["grid_ms"], 1),
    stat(h["window_ms"], 1),
    stat(h["median_fps"], 1),
    stat(h["p95_frame_ms"], 1),
    stat(h["share_over_25_ms"], 1, 100),
    stat(h["main_tasks_over_16_7_ms"], 0),
    stat(h["longest_main_task_ms"], 1),
  ]);
  const sources = overviewRows(p).map((h) => `- ${s(h["name"])}: ${s(h["history"])}.`);
  return [
    `The timeline panel shows a whole-history overview strip (\`web/src/overview/\`): the timeline worker indexes the history and aggregates operations per session and pixel column into typed arrays, and the detailed timeline below draws the transactions in the brushed window (aggregated per column above 1,500 transactions). Interaction: ${s(ov["interaction"])}. Frame times: ${s(ov["frames"])}; main-thread tasks: ${s(ov["main_tasks"])}. The page is not cross-origin isolated, so Chromium rounds frame times to 0.1 ms and a 16.67 ms frame reads as 16.6, 16.7 or 16.8 ms; the share over 25 ms counts frames that skipped at least one 60 Hz refresh.\n`,
    sources.join("\n") + "\n",
    table(
      ["History", "Page", "Index ms", "Overview grid ms", "Window query ms", "Median fps", "p95 frame ms", "Frames over 25 ms, %", "Main-thread tasks over 16.7 ms", "Longest main-thread task ms"],
      rows,
    ),
  ].join("\n");
}

/** The Browser section, or a note that nothing was measured. */
export function browserSection(): string {
  const p = readObj(rel("evidence/ui/perf.json"));
  if (p === null) return "## Browser\n\nNot measured: `evidence/ui/perf.json` is missing (`make bench-ui` writes it).\n";
  const checks = checkRows(p);
  const size = o(p["wasm_size"]);
  const js = o(p["initial_js"]);
  const fr = o(p["first_render"]);
  const fails = failures(p);
  return [
    "## Browser\n",
    `From \`evidence/ui/perf.json\`, written by \`${s(p["generated_by"])}\` (\`web/e2e/perf.bench.ts\`). ${s(p["browser"])}; ${s(p["machine"])}; ${String(n(p["runs"]) ?? 0)} runs per measurement, median with the minimum and maximum in brackets. Load averages are listed at the end of this section; on a shared host the times are noisy.\n`,
    table(["Target", "Measured", "Status"], summary(p, checks)),
    "\n### WASM start-up\n",
    startupText(p),
    "\n### WASM checks against native\n",
    `${s(p["wasm_check_method"])}\n`,
    table(["History", "Ops", "Native ms", "First check ms", "Warm check ms", "First / native", "Warm / native", "Status (warm)"], checks.rows),
    "\n### Sizes\n",
    `WASM: \`${s(size["file"])}\` after ${s(size["optimiser"])}: ${bytes(n(size["raw_bytes"]))} bytes raw, ${bytes(n(size["gzip_bytes"]))} gzip (level 9), ${bytes(n(size["brotli_bytes"]))} brotli (quality 11). The choice of optimisation level is recorded in ADR 0028.\n`,
    `Initial JavaScript: the scripts the production build's \`index.html\` loads (${a(js["files"]).map((f) => `\`${s(o(f)["file"])}\``).join(", ")}), ${bytes(n(js["raw_bytes"]))} bytes raw, ${bytes(n(js["gzip_bytes"]))} gzip (level 9). Lazily loaded views and the workers are not counted.\n`,
    "\n### First rendered demo scenario\n",
    `Chromium with \`Emulation.setCPUThrottlingRate\` ${String(n(fr["cpu_throttling_rate"]) ?? 0)}, ${s(fr["viewport"])}, \`vite preview\` of the production build on the same host (no network throttling). Measured: ${s(fr["definition"])}. Scenario: ${s(o(a(fr["runs"])[0])["scenario"]) || "-"}. Time: ${stat(fr["ms"], 0)} ms.\n`,
    "\n### Timeline\n",
    overviewText(p),
    "\n### Load average at the start of each run\n",
    table(["Measurement", "1, 5 and 15 minute load averages"], loads(p)),
    "\n### Failed runs\n",
    fails.length === 0 ? "None.\n" : fails.join("\n") + "\n",
  ].join("\n");
}
