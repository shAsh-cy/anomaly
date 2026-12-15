/**
 * Browser performance measurements: WASM start-up, first and warm checks
 * against native time, the WASM and initial JavaScript sizes, the first
 * rendered demo scenario under 4x CPU throttling, and frame times of the
 * timeline panel while the overview's brush moves. Run only by
 * `scripts/gate/bench-ui.sh` (`make bench-ui`) through
 * `playwright.perf.config.ts`; the normal end-to-end run does not match
 * this file. Writes raw results to $ANOMALY_PERF_OUT; every number in the
 * docs comes from that file.
 */
import { spawnSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { cpus, totalmem } from "node:os";
import { join } from "node:path";
import { type Browser, test } from "@playwright/test";
import { env, loadAverage, message, RUNS, sizes, stats, WEB } from "./perf-common";
import { overview } from "./perf-overview";
import { CHECK_METHOD, wasmChecks, wasmStartup } from "./perf-wasm";

// ---------------------------------------------------------------------------
// Target 2 and the JavaScript budget: sizes of the built files.

function wasmSize(): unknown {
  const v = spawnSync("wasm-opt", ["--version"], { encoding: "utf8" });
  return {
    file: "web/src/wasm/anomaly_wasm_bg.wasm",
    optimiser: `${v.stdout.trim()} ${readFileSync(join(WEB, "scripts", "build-wasm.sh"), "utf8").match(/wasm-opt (-O\w+)/)?.[1] ?? "?"} (web/scripts/build-wasm.sh)`,
    ...sizes(join(WEB, "src", "wasm", "anomaly_wasm_bg.wasm")),
  };
}

/** Scripts the production build's index.html loads before any interaction. */
function initialJs(): unknown {
  const html = readFileSync(join(WEB, "dist-prod", "index.html"), "utf8");
  const refs = [...html.matchAll(/<script[^>]*\ssrc="([^"]+\.js)"|<link[^>]*rel="modulepreload"[^>]*href="([^"]+\.js)"/g)]
    .map((m) => m[1] ?? m[2] ?? "")
    .filter((r) => r !== "");
  const files = [...new Set(refs)].map((r) => ({ file: `web/dist-prod${r}`, ...sizes(join(WEB, "dist-prod", r)) }));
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
    if (visible("h1.scenario-title") && visible(".ring-svg") && visible(".overview canvas") && visible(".timeline-canvas canvas") && visible(".step")) {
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
      "performance.now() at the first requestAnimationFrame callback, counted from navigation start, in which the first scenario's title (h1.scenario-title), witness ring (.ring-svg), overview strip canvas, detailed timeline canvas and first narration step (.step) are all in the page with a nonzero size",
    ms: stats(ms),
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
  // For debugging one measurement: ANOMALY_PERF_ONLY=startup|wasm|render|overview
  // skips the others (never for the committed file).
  const only = process.env.ANOMALY_PERF_ONLY ?? "";
  const want = (name: string): boolean => only === "" || only === name;
  const result = {
    generated_by: env("ANOMALY_PERF_COMMAND"),
    machine: `${cpus().length} CPUs, ${Math.floor(totalmem() / 1024 ** 3)} GiB RAM, shared host`,
    browser: `Chromium ${browser.version()} (Playwright, headless)`,
    runs: RUNS,
    load_average_start: loadAverage(),
    wasm_startup: want("startup") ? await wasmStartup(browser, base) : null,
    wasm_checks: want("wasm") ? await wasmChecks(browser, base, bin, data) : null,
    wasm_check_method: CHECK_METHOD,
    wasm_size: wasmSize(),
    initial_js: initialJs(),
    first_render: want("render") ? await firstRender(browser, base) : null,
    overview: want("overview") ? await overview(browser, base, data) : null,
    load_average_end: loadAverage(),
  };
  writeFileSync(out, JSON.stringify(result, null, 2) + "\n");
});
