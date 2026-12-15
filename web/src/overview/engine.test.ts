// @vitest-environment node
import { describe, expect, it } from "vitest";
import { TimelineEngine } from "./engine";
import type { FromTimeline } from "./protocol";
import { jsonl } from "./testHistory";

const text = jsonl([
  { process: 0, session: 4, start: 0, end: 10 },
  { process: 1, session: 9, start: 20, end: 30, type: "fail" },
  { process: 1, session: 9, start: 40 },
]);

function setup() {
  const out: { msg: FromTimeline; transfer: Transferable[] }[] = [];
  let t = 0;
  const engine = new TimelineEngine(
    (msg, transfer) => out.push({ msg, transfer }),
    () => (t += 2),
  );
  return { engine, out, last: () => out.at(-1) };
}

describe("timeline engine", () => {
  it("loads text and blobs and reports what it read", async () => {
    const { engine, last } = setup();
    await engine.handle({ type: "load", id: 1, source: text });
    const m = last()?.msg;
    expect(m?.type).toBe("loaded");
    if (m?.type !== "loaded") throw new Error("not loaded");
    expect(m.meta).toMatchObject({ ops: 5, processIds: Uint32Array.from([0, 1]), t0: 0, t1: 40, txns: 3, loadMs: 2 });
    expect([...m.meta.sessionIds]).toEqual([4, 9]);
    expect(last()?.transfer).toHaveLength(2);
    await engine.handle({ type: "load", id: 2, source: new Blob([text]) });
    expect(last()?.msg.type).toBe("loaded");
  });

  it("answers grid requests with transferable cells", async () => {
    const { engine, last } = setup();
    await engine.handle({ type: "load", id: 1, source: text });
    await engine.handle({ type: "grid", id: 2, load: 1, req: { t0: 0, t1: 40, bins: 4, maxLanes: 8, by: "session" } });
    const m = last()?.msg;
    if (m?.type !== "grid") throw new Error("no grid");
    expect([m.grid.lanes, m.grid.bins, m.ms]).toEqual([2, 4, 2]);
    expect(last()?.transfer).toEqual([m.grid.cells.buffer]);
  });

  it("answers windows with transactions, or a grid over the cap", async () => {
    const { engine, last } = setup();
    await engine.handle({ type: "load", id: 1, source: text });
    const shape = { bins: 4, maxLanes: 4, by: "process" as const };
    await engine.handle({ type: "window", id: 2, load: 1, req: { t0: 15, t1: 45, maxBars: 10, grid: shape } });
    let m = last()?.msg;
    if (m?.type !== "window") throw new Error("no window");
    expect(m.window.grid).toBeNull();
    expect([...(m.window.txns?.session ?? [])]).toEqual([9, 9]);
    expect(last()?.transfer).toHaveLength(6);
    await engine.handle({ type: "window", id: 3, load: 1, req: { t0: 0, t1: 45, maxBars: 1, grid: shape } });
    m = last()?.msg;
    if (m?.type !== "window") throw new Error("no window");
    expect(m.window.txns).toBeNull();
    expect(m.window.grid?.lanes).toBe(2);
  });

  it("marks requests for another load as stale and reports failures", async () => {
    const { engine, last } = setup();
    await engine.handle({ type: "grid", id: 1, load: 9, req: { t0: 0, t1: 1, bins: 1, maxLanes: 1, by: "session" } });
    expect(last()?.msg).toEqual({ type: "stale", id: 1 });
    await engine.handle({ type: "load", id: 2, source: "{:type :ok}" });
    expect(last()?.msg).toEqual({ type: "load-failed", id: 2, reason: "not-jsonl" });
    const broken = { size: 3, slice: () => ({ arrayBuffer: () => Promise.reject(new Error("io")) }) } as unknown as Blob;
    await engine.handle({ type: "load", id: 3, source: broken });
    expect(last()?.msg).toEqual({ type: "load-failed", id: 3, reason: "unreadable" });
    await engine.handle({ type: "window", id: 4, load: 3, req: { t0: 0, t1: 1, maxBars: 1, grid: { bins: 1, maxLanes: 1, by: "session" } } });
    expect(last()?.msg).toEqual({ type: "stale", id: 4 });
  });
});
