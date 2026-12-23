/**
 * Frame times of the timeline panel while a scripted brush moves across
 * the overview strip: 20,000 operations in the app (Check your own) and
 * 1,000,000 operations on the benchmark page, which mounts the same
 * components without the checker's 50 MB cap. Frame times come from
 * requestAnimationFrame; long main-thread tasks from a Chromium trace.
 */
import { closeSync, openSync, readFileSync, readSync, statSync } from "node:fs";
import { basename, join } from "node:path";
import { type Browser, expect, type Page } from "@playwright/test";
import { loadAverage, message, num, ROOT, RUNS, stats } from "./perf-common";

/** Committed family D history with a planted anomaly, appended to the 20,000-operation history. */
export const PLANTED_D = "evidence/planted/histories/B3-si-d-seed10.jsonl";
const SWEEP_MS = 4000;
/** The brushed window's width as a share of the history while it moves. */
const WINDOW_SHARE = 0.1;

/**
 * A serial family D history followed by the committed planted-bug history
 * `PLANTED_D` on its own table, processes and later times, so that the
 * checker finds an anomaly and the page shows the anomaly view.
 */
/** Lines in a file that ends with a newline, read in chunks (the 1,000,000-operation file is too large to hold as a string). */
function lineCount(path: string): number {
  const fd = openSync(path, "r");
  const chunk = Buffer.alloc(1 << 20);
  let lines = 0;
  try {
    for (let n = readSync(fd, chunk); n > 0; n = readSync(fd, chunk)) {
      for (let i = chunk.indexOf(10); i !== -1 && i < n; i = chunk.indexOf(10, i + 1)) lines++;
    }
  } finally {
    closeSync(fd);
  }
  return lines;
}

export function plantedHistory(serialPath: string): { text: string; ops: number } {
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
  const n = (l: Line, k: string): number => Number(l[k]);
  const procOffset = Math.max(...serial.map((l) => Math.max(n(l, "process"), n(l, "session")))) + 1;
  const timeOffset = Math.max(...serial.map((l) => n(l, "time"))) + 1;
  const moved = planted.map((l) => ({
    ...l,
    index: n(l, "index") + serial.length,
    process: n(l, "process") + procOffset,
    session: n(l, "session") + procOffset,
    time: n(l, "time") + timeOffset,
    txn: Array.isArray(l["txn"]) ? (l["txn"] as Line[]).map((m) => ({ ...m, tbl: n(m, "tbl") + tblOffset })) : l["txn"],
  }));
  const lines = [header, ...serial, ...moved].map((l) => JSON.stringify(l));
  return { text: lines.join("\n") + "\n", ops: serial.length + moved.length };
}

const FRAME_RECORDER = `(() => {
  const w = window; w.__frames = []; w.__recording = true; let last;
  const tick = (t) => { if (last !== undefined) w.__frames.push(t - last); last = t; if (w.__recording) requestAnimationFrame(tick); };
  requestAnimationFrame(tick);
})();`;

/** Make a window of `WINDOW_SHARE` at the start, then drag it back and forth for `SWEEP_MS`. */
async function brush(page: Page): Promise<number> {
  const plot = await page.locator(".overview-plot").boundingBox();
  if (plot === null) throw new Error("overview not laid out");
  const x0 = plot.x + 100;
  const w = plot.width - 108;
  const y = plot.y + 30;
  await page.mouse.move(x0 + w * 0.02, y);
  await page.mouse.down();
  await page.mouse.move(x0 + w * (0.02 + WINDOW_SHARE), y, { steps: 4 });
  await page.mouse.up();
  const grab = x0 + w * (0.02 + WINDOW_SHARE / 2);
  await page.mouse.move(grab, y);
  await page.mouse.down();
  const start = Date.now();
  let moves = 0;
  while (Date.now() - start < SWEEP_MS) {
    const x = grab + w * 0.42 * (1 - Math.cos(moves / 25));
    await page.mouse.move(x, y);
    moves++;
  }
  await page.mouse.up();
  return moves;
}

interface TraceEvent {
  name: string;
  ph: string;
  dur?: number;
  pid: number;
  tid: number;
  args?: { name?: string };
}

/** Top-level task events: "ThreadControllerImpl::RunTask" in current Chromium, "RunTask" in older ones (category toplevel). */
const TASK = new Set(["ThreadControllerImpl::RunTask", "RunTask"]);

/** Main-thread task durations of the renderer, in milliseconds, from a Chromium trace. */
export function mainTasks(trace: Buffer): number[] {
  const events = (JSON.parse(trace.toString("utf8")) as { traceEvents: TraceEvent[] }).traceEvents;
  const main = new Set(events.filter((e) => e.name === "thread_name" && e.args?.name === "CrRendererMain").map((e) => `${e.pid}:${e.tid}`));
  const tasks = events.filter((e) => TASK.has(e.name) && e.ph === "X" && main.has(`${e.pid}:${e.tid}`)).map((e) => (e.dur ?? 0) / 1000);
  // A sweep always runs tasks; none found means the trace format changed.
  if (tasks.length === 0) throw new Error("no renderer main-thread tasks in the trace");
  return tasks;
}

async function measure(browser: Browser, page: Page): Promise<Record<string, unknown>> {
  await page.evaluate(FRAME_RECORDER);
  await browser.startTracing(page, { categories: ["devtools.timeline", "toplevel"] });
  const moves = await brush(page);
  const trace = await browser.stopTracing();
  const frames = await page.evaluate(() => {
    const w = window as unknown as { __frames: number[]; __recording: boolean };
    w.__recording = false;
    return w.__frames;
  });
  const s = stats(frames);
  if (s === null) throw new Error("no frames recorded");
  const p95 = [...frames].sort((p, q) => p - q)[Math.floor(0.95 * (frames.length - 1))] ?? 0;
  const tasks = mainTasks(trace);
  return {
    moves,
    frames: frames.length,
    median_frame_ms: s.median,
    p95_frame_ms: p95,
    max_frame_ms: s.max,
    median_fps: 1000 / s.median,
    share_over_16_7_ms: frames.filter((f) => f > 16.7).length / frames.length,
    // Over 25 ms: at least one 60 Hz frame was skipped.
    share_over_25_ms: frames.filter((f) => f > 25).length / frames.length,
    main_tasks: tasks.length,
    main_tasks_over_16_7_ms: tasks.filter((t) => t > 16.7).length,
    longest_main_task_ms: Math.max(0, ...tasks),
    window_ms: await num(page, ".timeline", "data-window-ms"),
    window_mode: await page.locator(".timeline").getAttribute("data-window"),
  };
}

async function ready(page: Page): Promise<{ load_ms: number | null; grid_ms: number | null }> {
  await expect(page.locator('.overview[data-state="ready"]')).toBeVisible({ timeout: 600_000 });
  await expect(page.locator(".overview[data-grid-ms]")).toBeVisible({ timeout: 120_000 });
  return { load_ms: await num(page, ".overview", "data-load-ms"), grid_ms: await num(page, ".overview", "data-grid-ms") };
}

type Setup = (page: Page) => Promise<void>;

async function runs(browser: Browser, setup: Setup): Promise<{ runs: Record<string, unknown>[]; failures: string[] }> {
  const out: Record<string, unknown>[] = [];
  const failures: string[] = [];
  for (let i = 0; i < RUNS; i++) {
    const load = loadAverage();
    const context = await browser.newContext({ viewport: { width: 1366, height: 768 }, colorScheme: "light" });
    try {
      const page = await context.newPage();
      await setup(page);
      const r = await ready(page);
      out.push({ ...r, ...(await measure(browser, page)), load_average: load });
    } catch (e) {
      failures.push(message(e));
    } finally {
      await context.close();
    }
  }
  return { runs: out, failures };
}

function summarise(name: string, ops: number, history: string, page: string, r: { runs: Record<string, unknown>[]; failures: string[] }): unknown {
  const col = (k: string): number[] => r.runs.map((x) => Number(x[k])).filter((v) => Number.isFinite(v));
  return {
    name,
    ops,
    history,
    page,
    load_ms: stats(col("load_ms")),
    grid_ms: stats(col("grid_ms")),
    window_ms: stats(col("window_ms")),
    median_fps: stats(col("median_fps")),
    p95_frame_ms: stats(col("p95_frame_ms")),
    share_over_16_7_ms: stats(col("share_over_16_7_ms")),
    share_over_25_ms: stats(col("share_over_25_ms")),
    main_tasks_over_16_7_ms: stats(col("main_tasks_over_16_7_ms")),
    longest_main_task_ms: stats(col("longest_main_task_ms")),
    runs: r.runs,
    failures: r.failures,
  };
}

export async function overview(browser: Browser, base: string, data: string): Promise<unknown> {
  const h = plantedHistory(join(data, "d-20000.jsonl"));
  const app = await runs(browser, async (page) => {
    await page.goto(`${base}/#/check`);
    // No step budget: the default stops the cycle search before every anomaly is listed.
    await page.locator(".own-options select").selectOption("null");
    await page.locator('input[type="file"]').setInputFiles({ name: "overview-20000.jsonl", mimeType: "application/json", buffer: Buffer.from(h.text) });
    const status = page.locator(".own-status");
    await expect(status).toHaveAttribute("data-state", "anomalies", { timeout: 600_000 });
    await page.locator(".viewer-timeline").scrollIntoViewIfNeeded();
  });
  const big = join(data, "d-1000000.jsonl");
  const bigOps = lineCount(big) - 1;
  const bench = await runs(browser, async (page) => {
    await page.goto(`${base}/bench/overview.html#/__bench/h/${basename(big)}`);
  });
  return {
    interaction: `a ${WINDOW_SHARE * 100}% window is dragged on the overview strip, then moved back and forth for ${SWEEP_MS} ms with the mouse (pointer events), 1366x768, light theme, no CPU throttling`,
    frames: "intervals between requestAnimationFrame timestamps during the sweep",
    main_tasks: "top-level task events (ThreadControllerImpl::RunTask) of the renderer main thread in a Chromium trace (categories devtools.timeline and toplevel) recorded during the sweep",
    histories: [
      summarise("20,000 operations", h.ops, `serial family D, 20,000 operations (anomaly bench --runs 0 --families d --sizes 20000, seed 1), then ${PLANTED_D} on its own table, processes and later times`, "Check your own, after the in-browser check found the planted anomaly", app),
      summarise("1,000,000 operations", bigOps, `serial family D, 1,000,000 operations (anomaly bench --runs 0 --families d --sizes 1000000, seed 1), ${statSync(big).size} bytes`, "bench/overview.html: the same timeline panel without the checker, whose 50 MB cap the file exceeds", bench),
    ],
  };
}
