/**
 * Browser performance measurements: the WASM checker against native time,
 * the WASM and initial JavaScript sizes, the first rendered demo scenario
 * under 4x CPU throttling, and timeline frame times. Run only by
 * `scripts/gate/bench-ui.sh` (`make bench-ui`) through
 * `playwright.perf.config.ts`; the normal end-to-end run does not match
 * this file. Writes raw results to $ANOMALY_PERF_OUT; every number in the
 * docs comes from that file.
 */
import { spawnSync } from "node:child_process";
import { readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { cpus, totalmem } from "node:os";
import { basename, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { gzipSync, brotliCompressSync, constants } from "node:zlib";
import { type Browser, expect, type Page, test } from "@playwright/test";

const WEB = fileURLToPath(new URL("..", import.meta.url));
const ROOT = resolve(WEB, "..");
const RUNS = 5;
/** Committed family D history with a planted anomaly, appended to the timeline history. */
const PLANTED_D = "evidence/planted/histories/B3-si-d-seed10.jsonl";
const TIMELINE_SWEEP_MS = 4000;

function env(name: string): string {
  const v = process.env[name];
  if (v === undefined || v === "") throw new Error(`${name} is not set; run scripts/gate/bench-ui.sh`);
  return v;
}

interface Stats {
  median: number;
  min: number;
  max: number;
  n: number;
}

/** Lower median, min and max, as `anomaly bench` reports them. */
function stats(xs: number[]): Stats | null {
  const s = [...xs].sort((p, q) => p - q);
  const lo = s[0];
  const hi = s.at(-1);
  const med = s[Math.floor((s.length - 1) / 2)];
  if (lo === undefined || hi === undefined || med === undefined) return null;
  return { median: med, min: lo, max: hi, n: s.length };
}

function loadAverage(): string {
  return readFileSync("/proc/loadavg", "utf8").split(" ").slice(0, 3).join(" ");
}

/** First line of an error, without terminal colour codes. */
function message(e: unknown): string {
  const text = e instanceof Error ? e.message : String(e);
  return (text.replace(/\u001b\[[0-9;]*m/g, "").split("\n")[0] ?? "").trim();
}

/** The largest committed `.jsonl` history under evidence/. */
function largestEvidenceHistory(): string {
  const files: string[] = [];
  const walk = (dir: string): void => {
    for (const name of readdirSync(dir)) {
      const p = join(dir, name);
      if (statSync(p).isDirectory()) walk(p);
      else if (name.endsWith(".jsonl")) files.push(p);
    }
  };
  walk(join(ROOT, "evidence"));
  const sorted = files.sort((p, q) => statSync(q).size - statSync(p).size || p.localeCompare(q));
  const first = sorted[0];
  if (first === undefined) throw new Error("no .jsonl history under evidence/");
  return first;
}

function opCount(text: string): number {
  return text.split("\n").filter((l) => l.trim() !== "").length - 1;
}

// ---------------------------------------------------------------------------
// Target 1: WASM against native on the same history.

const PERF_PAGE = `<!doctype html><meta charset="utf-8"><title>wasm perf</title>
<script type="module">
import init, { check } from "/__perf/anomaly_wasm.js";
window.__perfCheck = async (name) => {
  const text = await (await fetch("/__perf/h/" + name)).text();
  const t0 = performance.now();
  const out = check(text, JSON.stringify({ max_bytes: 1000000000 }));
  const ms = performance.now() - t0;
  const r = JSON.parse(out);
  if (r.error) return { ms, inconsistent: -1, error: r.error.message };
  return { ms, inconsistent: r.models.filter((m) => m.verdict === "inconsistent").length, error: null };
};
await init();
window.__perfReady = true;
</script>`;

interface WasmRun {
  ms: number;
  inconsistent: number;
  error: string | null;
}

async function wasmOnce(browser: Browser, baseURL: string, histories: Map<string, string>, name: string): Promise<WasmRun> {
  const context = await browser.newContext();
  try {
    await context.route("**/__perf/**", async (route) => {
      const path = new URL(route.request().url()).pathname.slice("/__perf/".length);
      const wasmDir = join(WEB, "src", "wasm");
      if (path === "") return route.fulfill({ contentType: "text/html", body: PERF_PAGE });
      if (path === "anomaly_wasm.js") return route.fulfill({ contentType: "text/javascript", body: readFileSync(join(wasmDir, path)) });
      if (path === "anomaly_wasm_bg.wasm") return route.fulfill({ contentType: "application/wasm", body: readFileSync(join(wasmDir, path)) });
      const file = path.startsWith("h/") ? histories.get(path.slice(2)) : undefined;
      if (file === undefined) return route.fulfill({ status: 404, body: "" });
      return route.fulfill({ contentType: "text/plain", body: readFileSync(file) });
    });
    const page = await context.newPage();
    await page.goto(`${baseURL}/__perf/`);
    await page.waitForFunction(() => (window as unknown as { __perfReady?: boolean }).__perfReady === true);
    return await page.evaluate(
      (n) => (window as unknown as { __perfCheck: (n: string) => Promise<WasmRun> }).__perfCheck(n),
      name,
    );
  } finally {
    await context.close();
  }
}

interface NativeRun {
  ms: number;
  inconsistent: number;
}

function nativeOnce(bin: string, file: string): NativeRun {
  const r = spawnSync(bin, ["bench-child", file], { encoding: "utf8", maxBuffer: 1 << 24 });
  if (r.status !== 0) throw new Error(`bench-child failed: ${r.stderr}`);
  const v = JSON.parse(r.stdout) as { read_seconds: number; check_seconds: number; inconsistent_models: number };
  return { ms: (v.read_seconds + v.check_seconds) * 1000, inconsistent: v.inconsistent_models };
}

async function wasmVsNative(browser: Browser, baseURL: string, bin: string, data: string): Promise<unknown[]> {
  const cases = [
    { file: largestEvidenceHistory(), source: "largest committed history under evidence/" },
    { file: join(data, "a-10000.jsonl"), source: "generated: anomaly bench --runs 0 --families a --sizes 10000 (serial, seed 1)" },
    { file: join(data, "d-100000.jsonl"), source: "generated: anomaly bench --runs 0 --families d --sizes 100000 (serial, seed 1)" },
  ];
  const histories = new Map(cases.map((c) => [basename(c.file), c.file]));
  const out: unknown[] = [];
  for (const c of cases) {
    const text = readFileSync(c.file, "utf8");
    const runs: unknown[] = [];
    const failures: string[] = [];
    const native: number[] = [];
    const wasm: number[] = [];
    for (let i = 0; i < RUNS; i++) {
      // Native and WASM alternate so that both see the same load.
      const load = loadAverage();
      try {
        const n = nativeOnce(bin, c.file);
        const w = await wasmOnce(browser, baseURL, histories, basename(c.file));
        if (w.error !== null) throw new Error(`wasm: ${w.error}`);
        if (w.inconsistent !== n.inconsistent) throw new Error(`verdicts differ: native ${n.inconsistent}, wasm ${w.inconsistent}`);
        native.push(n.ms);
        wasm.push(w.ms);
        runs.push({ native_ms: n.ms, wasm_ms: w.ms, inconsistent_models: n.inconsistent, load_average: load });
      } catch (e) {
        failures.push(message(e));
      }
    }
    const isGenerated = c.file.startsWith(data);
    out.push({
      history: isGenerated ? basename(c.file) : relative(ROOT, c.file),
      source: c.source,
      ops: opCount(text),
      bytes: Buffer.byteLength(text),
      native_ms: stats(native),
      wasm_ms: stats(wasm),
      runs,
      failures,
    });
  }
  return out;
}

// ---------------------------------------------------------------------------
// Target 2 and the JavaScript budget: sizes of the built files.

function sizes(file: string): { raw_bytes: number; gzip_bytes: number; brotli_bytes: number } {
  const data = readFileSync(file);
  return {
    raw_bytes: data.length,
    gzip_bytes: gzipSync(data, { level: 9 }).length,
    brotli_bytes: brotliCompressSync(data, { params: { [constants.BROTLI_PARAM_QUALITY]: 11 } }).length,
  };
}

function wasmSize(): unknown {
  const v = spawnSync("wasm-opt", ["--version"], { encoding: "utf8" });
  return {
    file: "web/src/wasm/anomaly_wasm_bg.wasm",
    optimiser: `${v.stdout.trim()} -Oz (web/scripts/build-wasm.sh)`,
    ...sizes(join(WEB, "src", "wasm", "anomaly_wasm_bg.wasm")),
  };
}

/** Scripts the built index.html loads before any interaction. */
function initialJs(): unknown {
  const html = readFileSync(join(WEB, "dist", "index.html"), "utf8");
  const refs = [...html.matchAll(/<script[^>]*\ssrc="([^"]+\.js)"|<link[^>]*rel="modulepreload"[^>]*href="([^"]+\.js)"/g)]
    .map((m) => m[1] ?? m[2] ?? "")
    .filter((r) => r !== "");
  const files = [...new Set(refs)].map((r) => ({ file: `web/dist${r}`, ...sizes(join(WEB, "dist", r)) }));
  return {
    files,
    raw_bytes: files.reduce((t, f) => t + f.raw_bytes, 0),
    gzip_bytes: files.reduce((t, f) => t + f.gzip_bytes, 0),
  };
}

// ---------------------------------------------------------------------------
// Target 3: first rendered demo scenario under 4x CPU throttling.

/** Polls each animation frame from navigation start for the rendered scenario. */
const FIRST_SCENARIO_PROBE = `(() => {
  const visible = (sel) => { const e = document.querySelector(sel); if (!e) return false; const r = e.getBoundingClientRect(); return r.width > 0 && r.height > 0; };
  const tick = () => {
    if (visible("h1.scenario-title") && visible(".ring-svg") && visible(".viewer-timeline canvas") && visible(".step")) {
      window.__firstScenario = { ms: performance.now(), title: document.querySelector("h1.scenario-title").textContent };
      return;
    }
    requestAnimationFrame(tick);
  };
  requestAnimationFrame(tick);
})();`;

async function firstRender(browser: Browser, baseURL: string): Promise<unknown> {
  const runs: unknown[] = [];
  const failures: string[] = [];
  const ms: number[] = [];
  for (let i = 0; i < RUNS; i++) {
    const load = loadAverage();
    const context = await browser.newContext({ viewport: { width: 1366, height: 768 }, colorScheme: "light" });
    try {
      const page = await context.newPage();
      const cdp = await context.newCDPSession(page);
      await cdp.send("Emulation.setCPUThrottlingRate", { rate: 4 });
      await page.addInitScript({ content: FIRST_SCENARIO_PROBE });
      await page.goto(`${baseURL}/`);
      await page.waitForFunction(() => "__firstScenario" in window, null, { timeout: 120_000 });
      const r = await page.evaluate(() => (window as unknown as { __firstScenario: { ms: number; title: string } }).__firstScenario);
      ms.push(r.ms);
      runs.push({ ms: r.ms, scenario: r.title, load_average: load });
    } catch (e) {
      failures.push(message(e));
    } finally {
      await context.close();
    }
  }
  return {
    cpu_throttling_rate: 4,
    viewport: "1366x768, light theme, new browser context per run (empty cache)",
    definition:
      "performance.now() at the first requestAnimationFrame callback, counted from navigation start, in which the first scenario's title (h1.scenario-title), witness ring (.ring-svg), timeline canvas and first narration step (.step) are all in the page with a nonzero size",
    ms: stats(ms),
    runs,
    failures,
  };
}

// ---------------------------------------------------------------------------
// Target 4: timeline frame times with a 20,000-operation history loaded.

/**
 * A serial family D history of 20,000 operations followed by the committed
 * planted-bug history `PLANTED_D` on its own table, processes and later
 * times, so that the checker finds an anomaly and the page shows a timeline.
 */
function timelineHistory(serialPath: string): { text: string; ops: number } {
  type Line = Record<string, unknown>;
  const read = (p: string): Line[] =>
    readFileSync(p, "utf8")
      .split("\n")
      .filter((l) => l.trim() !== "")
      .map((l) => JSON.parse(l) as Line);
  const [sh, ...serial] = read(serialPath);
  const [ph, ...planted] = read(join(ROOT, PLANTED_D));
  if (sh === undefined || ph === undefined) throw new Error("empty history");
  const tables = sh["tables"] as string[];
  const tblOffset = tables.length;
  const header = { ...sh, tables: [...tables, ...(ph["tables"] as string[]).map((t) => `${t}_planted`)] };
  const num = (l: Line, k: string): number => Number(l[k]);
  const procOffset = Math.max(...serial.map((l) => Math.max(num(l, "process"), num(l, "session")))) + 1;
  const timeOffset = Math.max(...serial.map((l) => num(l, "time"))) + 1;
  const moved = planted.map((l) => ({
    ...l,
    index: num(l, "index") + serial.length,
    process: num(l, "process") + procOffset,
    session: num(l, "session") + procOffset,
    time: num(l, "time") + timeOffset,
    txn: Array.isArray(l["txn"]) ? (l["txn"] as Line[]).map((m) => ({ ...m, tbl: num(m, "tbl") + tblOffset })) : l["txn"],
  }));
  const lines = [header, ...serial, ...moved].map((l) => JSON.stringify(l));
  return { text: lines.join("\n") + "\n", ops: serial.length + moved.length };
}

const FRAME_RECORDER = `(() => {
  const w = window; w.__frames = []; w.__recording = true; let last;
  const tick = (t) => { if (last !== undefined) w.__frames.push(t - last); last = t; if (w.__recording) requestAnimationFrame(tick); };
  requestAnimationFrame(tick);
})();`;

async function sweep(page: Page): Promise<void> {
  const box = await page.locator(".timeline-canvas").boundingBox();
  if (box === null) throw new Error("timeline canvas not laid out");
  const start = Date.now();
  let i = 0;
  let mode = 0;
  while (Date.now() - start < TIMELINE_SWEEP_MS) {
    // Hover across the canvas (hit test and tooltip on every move); every
    // 40 moves switch the lanes between process and session (relayout and redraw).
    if (i > 0 && i % 40 === 0) {
      mode = 1 - mode;
      await page.getByRole("button", { name: mode === 1 ? "by session" : "by process" }).click();
    }
    const x = box.x + box.width * (0.5 + 0.47 * Math.sin(i / 9));
    const y = box.y + box.height * (0.5 + 0.4 * Math.sin(i / 5));
    await page.mouse.move(x, y);
    i++;
  }
}

async function timeline(browser: Browser, baseURL: string, data: string): Promise<unknown> {
  const h = timelineHistory(join(data, "d-20000.jsonl"));
  const runs: unknown[] = [];
  const failures: string[] = [];
  const fps: number[] = [];
  const over: number[] = [];
  const dropped: number[] = [];
  let bars = "";
  for (let i = 0; i < RUNS; i++) {
    const load = loadAverage();
    const context = await browser.newContext({ viewport: { width: 1366, height: 768 }, colorScheme: "light" });
    try {
      const page = await context.newPage();
      await page.goto(`${baseURL}/#/check`);
      // No step budget: the default stops the cycle search before every anomaly is listed.
      await page.locator(".own-options select").selectOption("null");
      await page.locator('input[type="file"]').setInputFiles({ name: "timeline-20000.jsonl", mimeType: "application/json", buffer: Buffer.from(h.text) });
      const status = page.locator(".own-status");
      await expect(status).not.toHaveAttribute("data-state", /^(empty|loading|progress)$/, { timeout: 300_000 });
      const state = await status.getAttribute("data-state");
      if (state !== "anomalies") throw new Error(`the check ended in state ${String(state)}, not anomalies: ${(await status.innerText()).replace(/\s+/g, " ").slice(0, 300)}`);
      const canvas = page.locator(".viewer-timeline canvas");
      await canvas.scrollIntoViewIfNeeded();
      bars = (await canvas.getAttribute("aria-label")) ?? "";
      await page.evaluate(FRAME_RECORDER);
      await sweep(page);
      const frames = await page.evaluate(() => {
        const w = window as unknown as { __frames: number[]; __recording: boolean };
        w.__recording = false;
        return w.__frames;
      });
      const s = stats(frames);
      if (s === null) throw new Error("no frames recorded");
      const p95 = [...frames].sort((p, q) => p - q)[Math.floor(0.95 * (frames.length - 1))] ?? 0;
      const share = frames.filter((f) => f > 16.7).length / frames.length;
      // Over 25 ms: at least one 60 Hz frame was skipped.
      const missed = frames.filter((f) => f > 25).length / frames.length;
      fps.push(1000 / s.median);
      over.push(share);
      dropped.push(missed);
      runs.push({ frames: frames.length, median_frame_ms: s.median, p95_frame_ms: p95, max_frame_ms: s.max, median_fps: 1000 / s.median, share_over_16_7_ms: share, share_over_25_ms: missed, load_average: load });
    } catch (e) {
      failures.push(message(e));
    } finally {
      await context.close();
    }
  }
  return {
    history_ops: h.ops,
    history: `serial family D, 20,000 operations (anomaly bench --runs 0 --families d --sizes 20000, seed 1), then ${PLANTED_D} on its own table, processes and later times`,
    timeline_label: bars,
    timeline_transactions: Number(/of (\d+) transactions/.exec(bars)?.[1] ?? "0"),
    interaction: `${TIMELINE_SWEEP_MS} ms of mouse moves across the timeline canvas, switching the lanes between process and session every 40 moves`,
    cpu_throttling_rate: 1,
    median_fps: stats(fps),
    share_over_16_7_ms: stats(over),
    share_over_25_ms: stats(dropped),
    runs,
    failures,
  };
}

// ---------------------------------------------------------------------------

test("browser performance", async ({ browser, baseURL }) => {
  test.setTimeout(60 * 60_000);
  const base = baseURL ?? "";
  const bin = env("ANOMALY_PERF_BIN");
  const data = env("ANOMALY_PERF_DATA");
  const out = env("ANOMALY_PERF_OUT");
  // For debugging one measurement: ANOMALY_PERF_ONLY=wasm|render|timeline
  // skips the others (never for the committed file).
  const only = process.env.ANOMALY_PERF_ONLY ?? "";
  const want = (name: string): boolean => only === "" || only === name;
  const result = {
    generated_by: env("ANOMALY_PERF_COMMAND"),
    machine: `${cpus().length} CPUs, ${Math.floor(totalmem() / 1024 ** 3)} GiB RAM, shared host`,
    browser: `Chromium ${browser.version()} (Playwright, headless)`,
    runs: RUNS,
    load_average_start: loadAverage(),
    wasm_vs_native: want("wasm") ? await wasmVsNative(browser, base, bin, data) : null,
    wasm_size: wasmSize(),
    initial_js: initialJs(),
    first_render: want("render") ? await firstRender(browser, base) : null,
    timeline: want("timeline") ? await timeline(browser, base, data) : null,
    load_average_end: loadAverage(),
  };
  writeFileSync(out, JSON.stringify(result, null, 2) + "\n");
});
