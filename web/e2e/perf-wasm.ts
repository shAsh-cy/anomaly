/**
 * WASM checker timings, measured separately: start-up (fetch, compile,
 * instantiate), the first check of a module instance, and warm checks of
 * the same instance, against native time on the same history.
 */
import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { basename, join, relative } from "node:path";
import type { Browser, Page } from "@playwright/test";
import { loadAverage, largestEvidenceHistory, message, num, opCount, ROOT, RUNS, stats, WEB } from "./perf-common";

/** Checks per page: the first, then warm ones on the same module instance. */
const CHECKS = 5;
const THROTTLE = 4;

// ---------------------------------------------------------------------------
// Start-up with 4x CPU throttling.

/**
 * The same start-up steps as the app's worker, on the page's main thread:
 * Chromium applies CPU throttling to pages only ("Operation is only
 * supported for pages, not workers"), so this is the throttled measurement.
 */
const STARTUP_PAGE = `<!doctype html><meta charset="utf-8"><title>wasm start-up</title>
<script type="module">
const t0 = performance.now();
const glue = import("/__perf/anomaly_wasm.js");
const module = await WebAssembly.compileStreaming(fetch("/__perf/anomaly_wasm_bg.wasm"));
const init = (await glue).default;
const t1 = performance.now();
await init({ module_or_path: module });
const t2 = performance.now();
window.__startup = { compile_ms: t1 - t0, instantiate_ms: t2 - t1, total_ms: t2 - t0 };
</script>`;

async function servePerf(page: Page, extra: Map<string, string> = new Map()): Promise<void> {
  await page.route("**/__perf/**", async (route) => {
    const path = new URL(route.request().url()).pathname.slice("/__perf/".length);
    const wasmDir = join(WEB, "src", "wasm");
    if (path === "") return route.fulfill({ contentType: "text/html", body: STARTUP_PAGE });
    if (path === "anomaly_wasm.js") return route.fulfill({ contentType: "text/javascript", body: readFileSync(join(wasmDir, path)) });
    if (path === "anomaly_wasm_bg.wasm") return route.fulfill({ contentType: "application/wasm", body: readFileSync(join(wasmDir, path)) });
    const file = extra.get(path);
    return file === undefined ? route.fulfill({ status: 404, body: "" }) : route.fulfill({ contentType: "text/plain", body: readFileSync(file) });
  });
}

interface Startup {
  total_ms: number;
  compile_ms: number;
  instantiate_ms: number;
}

/** The app's checker start-up, read from the Check your own view. */
async function appStartup(page: Page, base: string): Promise<Startup & { spawn_ms: number }> {
  await page.goto(`${base}/#/check`);
  const sel = '.own-checker[data-ready="true"]';
  await page.locator(sel).waitFor({ timeout: 120_000 });
  const read = async (attr: string): Promise<number> => (await num(page, sel, attr)) ?? NaN;
  return {
    total_ms: await read("data-startup-ms"),
    compile_ms: await read("data-compile-ms"),
    instantiate_ms: await read("data-instantiate-ms"),
    spawn_ms: await read("data-spawn-ms"),
  };
}

export async function wasmStartup(browser: Browser, base: string): Promise<unknown> {
  const worker: Startup[] = [];
  const main: Startup[] = [];
  const runs: unknown[] = [];
  const failures: string[] = [];
  for (let i = 0; i < RUNS; i++) {
    const load = loadAverage();
    const context = await browser.newContext();
    try {
      const page = await context.newPage();
      const cdp = await context.newCDPSession(page);
      await cdp.send("Emulation.setCPUThrottlingRate", { rate: THROTTLE });
      await servePerf(page);
      const w = await appStartup(page, base);
      await page.goto(`${base}/__perf/`);
      await page.waitForFunction(() => "__startup" in window, null, { timeout: 120_000 });
      const m = await page.evaluate(() => (window as unknown as { __startup: Startup }).__startup);
      worker.push(w);
      main.push(m);
      runs.push({ worker: w, main_thread: m, load_average: load });
    } catch (e) {
      failures.push(message(e));
    } finally {
      await context.close();
    }
  }
  const pick = (xs: Startup[], k: keyof Startup) => stats(xs.map((x) => x[k]));
  return {
    cpu_throttling_rate: THROTTLE,
    definition:
      "fetch, compile and instantiate of the WASM module: WebAssembly.compileStreaming of the binary (with the wasm-bindgen glue loaded in parallel), then instantiation; new browser context per run (empty cache)",
    main_thread: { total_ms: pick(main, "total_ms"), compile_ms: pick(main, "compile_ms"), instantiate_ms: pick(main, "instantiate_ms") },
    worker: { total_ms: pick(worker, "total_ms"), compile_ms: pick(worker, "compile_ms"), instantiate_ms: pick(worker, "instantiate_ms") },
    worker_note:
      "the app's checker worker, timed inside the worker; Chromium does not throttle workers, so these run at full speed while the page is throttled",
    runs,
    failures,
  };
}

// ---------------------------------------------------------------------------
// First and warm checks against native time.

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

interface PageChecks {
  startup_ms: number;
  checks: number[];
  inconsistent: number;
}

/** Check one history `CHECKS` times in one page with the app's shared checker. */
async function appChecks(browser: Browser, base: string, file: string): Promise<PageChecks> {
  const context = await browser.newContext({ viewport: { width: 1366, height: 768 } });
  try {
    const page = await context.newPage();
    const s = await appStartup(page, base);
    await page.locator(".own-options select").selectOption("null");
    const buffer = readFileSync(file);
    const checks: number[] = [];
    let inconsistent = -1;
    for (let i = 1; i <= CHECKS; i++) {
      await page.locator('input[type="file"]').setInputFiles({ name: basename(file), mimeType: "application/json", buffer });
      const sel = `.own-timing[data-check-number="${i}"]`;
      await page.locator(sel).waitFor({ timeout: 600_000 });
      checks.push((await num(page, sel, "data-check-ms")) ?? NaN);
      inconsistent = (await num(page, sel, "data-inconsistent")) ?? -1;
    }
    return { startup_ms: s.total_ms, checks, inconsistent };
  } finally {
    await context.close();
  }
}

export async function wasmChecks(browser: Browser, base: string, bin: string, data: string): Promise<unknown[]> {
  const cases = [
    { file: largestEvidenceHistory(), source: "largest committed history under evidence/" },
    { file: join(data, "a-10000.jsonl"), source: "generated: anomaly bench --runs 0 --families a --sizes 10000 (serial, seed 1)" },
    { file: join(data, "d-100000.jsonl"), source: "generated: anomaly bench --runs 0 --families d --sizes 100000 (serial, seed 1)" },
  ];
  const out: unknown[] = [];
  for (const c of cases) {
    const text = readFileSync(c.file, "utf8");
    const runs: unknown[] = [];
    const failures: string[] = [];
    const native: number[] = [];
    const first: number[] = [];
    const warm: number[] = [];
    const startup: number[] = [];
    for (let i = 0; i < RUNS; i++) {
      // Native and WASM alternate so that both see the same load.
      const load = loadAverage();
      try {
        const n = nativeOnce(bin, c.file);
        const w = await appChecks(browser, base, c.file);
        if (w.inconsistent !== n.inconsistent) throw new Error(`verdicts differ: native ${n.inconsistent}, wasm ${w.inconsistent}`);
        native.push(n.ms);
        startup.push(w.startup_ms);
        first.push(w.checks[0] ?? NaN);
        warm.push(...w.checks.slice(1));
        runs.push({ native_ms: n.ms, startup_ms: w.startup_ms, checks_ms: w.checks, inconsistent_models: n.inconsistent, load_average: load });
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
      startup_ms: stats(startup),
      first_check_ms: stats(first),
      warm_check_ms: stats(warm),
      runs,
      failures,
    });
  }
  return out;
}

export const CHECK_METHOD = `Native: anomaly bench-child <file> in a fresh process, read plus check (all eight models, no budget). WASM: the app's Check your own view in a new browser context per run, no CPU throttling, no step budget; the file is checked ${CHECKS} times by the same module instance, and the worker times each check call (parse, check, report encoding). First check: the first call after start-up; warm checks: the other ${CHECKS - 1}. Native and WASM runs alternate; both must give the same number of inconsistent models.`;
