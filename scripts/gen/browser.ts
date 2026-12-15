// The "Browser" section of docs/BENCHMARKS.md from evidence/ui/perf.json,
// written by `make bench-ui` (web/e2e/perf.bench.ts). The targets are the
// browser targets of the build specification; every measured value comes
// from the evidence file.
import { type Json, type Obj, a, n, o, readObj, rel, s, table } from "./lib.ts";

/** Ratio of WASM to native time, at most. */
const WASM_RATIO = 3;
/** First rendered scenario under 4x CPU throttling, milliseconds, median. */
const FIRST_RENDER_MS = 1000;
/** Frames per second during timeline interaction. */
const FPS = 60;
/** One frame at 60 frames per second, milliseconds, as the target states it. */
const FRAME_MS = 16.7;
/** Operations the timeline target names. */
const TIMELINE_OPS = 20_000;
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

function failures(rows: Obj[]): string[] {
  return rows.flatMap((r) => a(r["failures"]).map((f) => `- ${s(r["history"]) || "run"}: ${s(f)}`));
}

function wasmRows(p: Obj): { rows: string[][]; worst: number | null } {
  let worst: number | null = null;
  const rows = a(p["wasm_vs_native"]).map(o).map((r) => {
    const [nat, w] = [med(r["native_ms"]), med(r["wasm_ms"])];
    const ratio = nat === null || w === null || nat <= 0 ? null : w / nat;
    if (ratio !== null) worst = worst === null ? ratio : Math.max(worst, ratio);
    return [
      `\`${s(r["history"])}\``,
      s(r["source"]),
      String(n(r["ops"]) ?? 0),
      stat(r["native_ms"], 1),
      stat(r["wasm_ms"], 1),
      ratio === null ? "-" : ratio.toFixed(2),
      verdict(ratio === null ? null : ratio <= WASM_RATIO),
    ];
  });
  return { rows, worst };
}

function loads(p: Obj): string[][] {
  const out: string[][] = [];
  for (const r of a(p["wasm_vs_native"]).map(o)) {
    out.push([`WASM and native, \`${s(r["history"])}\``, a(r["runs"]).map((x) => s(o(x)["load_average"])).join("; ")]);
  }
  for (const [name, key] of [["First rendered scenario", "first_render"], ["Timeline", "timeline"]] as const) {
    out.push([name, a(o(p[key])["runs"]).map((x) => s(o(x)["load_average"])).join("; ")]);
  }
  return out;
}

/** The Browser section, or a note that nothing was measured. */
export function browserSection(): string {
  const p = readObj(rel("evidence/ui/perf.json"));
  if (p === null) return "## Browser\n\nNot measured: `evidence/ui/perf.json` is missing (`make bench-ui` writes it).\n";
  const wasm = wasmRows(p);
  const size = o(p["wasm_size"]);
  const js = o(p["initial_js"]);
  const fr = o(p["first_render"]);
  const tl = o(p["timeline"]);
  const frMed = med(fr["ms"]);
  const fpsMed = med(tl["median_fps"]);
  const jsGzip = n(js["gzip_bytes"]);
  const tlOps = n(tl["history_ops"]) ?? 0;
  const summary = [
    [
      `WASM checker within ${WASM_RATIO} times native time on the same history`,
      wasm.worst === null ? "-" : `largest median ratio ${wasm.worst.toFixed(2)}`,
      verdict(wasm.worst === null ? null : wasm.worst <= WASM_RATIO),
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
    [
      `Timeline interaction at ${FPS} frames per second for ${TIMELINE_OPS.toLocaleString("en-US")} operations`,
      `${tlOps.toLocaleString("en-US")}-operation history, witness cycle of ${String(n(tl["timeline_transactions"]) ?? 0)} transactions drawn: median ${stat(tl["median_fps"], 1)} fps; frames over ${FRAME_MS} ms ${stat(tl["share_over_16_7_ms"], 1, 100)}%, over 25 ms ${stat(tl["share_over_25_ms"], 1, 100)}%`,
      fpsMed === null ? "not measured" : "missed: the timeline draws the witness cycle's transactions only, not the history (below)",
    ],
    [
      `Initial JavaScript under ${bytes(INITIAL_JS_GZIP)} bytes gzip, WASM excluded`,
      `${bytes(jsGzip)} bytes`,
      verdict(jsGzip === null ? null : jsGzip < INITIAL_JS_GZIP),
    ],
  ];
  const fails = [
    ...failures(a(p["wasm_vs_native"]).map(o)),
    ...a(fr["failures"]).map((f) => `- first render: ${s(f)}`),
    ...a(tl["failures"]).map((f) => `- timeline: ${s(f)}`),
  ];
  return [
    "## Browser\n",
    `From \`evidence/ui/perf.json\`, written by \`${s(p["generated_by"])}\` (\`web/e2e/perf.bench.ts\`). ${s(p["browser"])}; ${s(p["machine"])}; ${String(n(p["runs"]) ?? 0)} runs per measurement, median with the minimum and maximum in brackets. The host was shared with other workloads (load averages at the end of this section), so the times are noisy.\n`,
    table(["Target", "Measured", "Status"], summary),
    "\n### WASM against native\n",
    "Native: `anomaly bench-child <file>` in a fresh process, read plus check (all eight models, no budget). WASM: one `check` call of the wasm-bindgen module (parse, check with the same defaults, report encoding) in a fresh browser page, timed with `performance.now()` after the module has started and the text has been fetched. Native and WASM runs alternate; both must give the same number of inconsistent models.\n",
    table(["History", "Source", "Ops", "Native ms", "WASM ms", "WASM / native (medians)", "Status"], wasm.rows),
    "\n### Sizes\n",
    `WASM: \`${s(size["file"])}\` after ${s(size["optimiser"])}: ${bytes(n(size["raw_bytes"]))} bytes raw, ${bytes(n(size["gzip_bytes"]))} gzip (level 9), ${bytes(n(size["brotli_bytes"]))} brotli (quality 11).\n`,
    `Initial JavaScript: the scripts \`web/dist/index.html\` loads (${a(js["files"]).map((f) => `\`${s(o(f)["file"])}\``).join(", ")}), ${bytes(n(js["raw_bytes"]))} bytes raw, ${bytes(jsGzip)} gzip (level 9). Lazily loaded views and the worker are not counted.\n`,
    "\n### First rendered demo scenario\n",
    `Chromium with \`Emulation.setCPUThrottlingRate\` ${String(n(fr["cpu_throttling_rate"]) ?? 0)}, ${s(fr["viewport"])}, \`vite preview\` of the production build on the same host (no network throttling). Measured: ${s(fr["definition"])}. Scenario: ${s(o(a(fr["runs"])[0])["scenario"]) || "-"}. Time: ${stat(fr["ms"], 0)} ms.\n`,
    "\n### Timeline\n",
    `The timeline (\`web/src/explorer/Timeline.tsx\`) draws one bar per transaction of the selected anomaly's witness cycle, not the whole history, so a ${TIMELINE_OPS.toLocaleString("en-US")}-operation history cannot be shown in it. Measured instead: a ${tlOps.toLocaleString("en-US")}-operation history (${s(tl["history"])}) checked in Check your own with no step budget, whose first anomaly the page shows ("${s(tl["timeline_label"])}"); then ${s(tl["interaction"])}, no CPU throttling. Frame times are the intervals between \`requestAnimationFrame\` timestamps. The page is not cross-origin isolated, so Chromium rounds these to 0.1 ms and a 16.67 ms frame reads as 16.6, 16.7 or 16.8 ms: the share over ${FRAME_MS} ms counts that rounding as well as late frames. The share over 25 ms counts frames that skipped at least one 60 Hz refresh.\n`,
    table(
      ["Median fps", `Share of frames over ${FRAME_MS} ms, %`, "Share of frames over 25 ms, %"],
      [[stat(tl["median_fps"], 1), stat(tl["share_over_16_7_ms"], 1, 100), stat(tl["share_over_25_ms"], 1, 100)]],
    ),
    "\n### Load average at the start of each run\n",
    table(["Measurement", "1, 5 and 15 minute load averages"], loads(p)),
    "\n### Failed runs\n",
    fails.length === 0 ? "None.\n" : fails.join("\n") + "\n",
  ].join("\n");
}
