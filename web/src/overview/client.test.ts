import { describe, expect, it, vi } from "vitest";
import { sharedTimeline, TimelineClient, type TimelineWorkerLike } from "./client";
import { InProcessTimeline } from "./inProcess";
import type { FromTimeline, ToTimeline } from "./protocol";
import { jsonl } from "./testHistory";

const text = jsonl([
  { process: 0, session: 0, start: 0, end: 10 },
  { process: 1, session: 1, start: 5, end: 30 },
]);
const shape = { bins: 10, maxLanes: 4, by: "session" as const };

class HeldWorker implements TimelineWorkerLike {
  sent: ToTimeline[] = [];
  onmessage: ((event: MessageEvent<FromTimeline>) => void) | null = null;
  onerror: ((event: ErrorEvent) => void) | null = null;
  terminated = false;
  postMessage(msg: ToTimeline): void {
    this.sent.push(msg);
  }
  terminate(): void {
    this.terminated = true;
  }
  reply(msg: FromTimeline): void {
    this.onmessage?.(new MessageEvent("message", { data: msg }));
  }
}

describe("timeline client", () => {
  it("loads once per source and answers grid and window requests", async () => {
    const client = new TimelineClient(() => new InProcessTimeline());
    const a = client.load(text);
    expect(client.load(text)).toBe(a);
    const r = await a;
    if (!r.ok) throw new Error("load failed");
    expect(r.meta.ops).toBe(4);
    const g = await client.grid(r.load, { t0: 0, t1: 30, ...shape });
    expect(g?.grid.bins).toBe(10);
    const w = await client.window(r.load, { t0: 0, t1: 30, maxBars: 10, grid: shape });
    expect(w?.txns?.n).toBe(2);
    expect(await client.grid(r.load + 99, { t0: 0, t1: 30, ...shape })).toBeNull();
    expect(await client.load("not a history")).toEqual({ ok: false, reason: "not-jsonl" });
  });

  it("keeps one window request in flight and drops the ones replaced while waiting", () => {
    const w = new HeldWorker();
    const client = new TimelineClient(() => w);
    const req = (t1: number) => client.window(1, { t0: 0, t1, maxBars: 5, grid: shape });
    const first = req(1);
    const second = req(2);
    const third = req(3);
    expect(w.sent.map((m) => m.type === "window" && m.req.t1)).toEqual([1]);
    const reply = (id: number, t1: number): FromTimeline => ({ type: "window", id, window: { t0: 0, t1, txns: null, grid: null, ms: 0 } });
    w.reply(reply(w.sent[0]?.id ?? 0, 1));
    expect(w.sent.map((m) => m.type === "window" && m.req.t1)).toEqual([1, 3]);
    w.reply(reply(w.sent[1]?.id ?? 0, 3));
    return Promise.all([first, second, third]).then(([a, b, c]) => {
      expect(a?.t1).toBe(1);
      expect(b).toBeNull();
      expect(c?.t1).toBe(3);
    });
  });

  it("resolves pending requests when the worker fails or is missing", async () => {
    const w = new HeldWorker();
    const client = new TimelineClient(() => w);
    const load = client.load(text);
    const ev = new ErrorEvent("error");
    const prevent = vi.spyOn(ev, "preventDefault");
    w.onerror?.(ev);
    expect(prevent).toHaveBeenCalled();
    expect(await load).toEqual({ ok: false, reason: "no-worker" });
    expect(w.terminated).toBe(true);
    const none = new TimelineClient(() => {
      throw new Error("no workers");
    });
    expect(await none.load(text)).toEqual({ ok: false, reason: "no-worker" });
    expect(await none.window(1, { t0: 0, t1: 1, maxBars: 1, grid: shape })).toBeNull();
    none.dispose();
  });

  it("shares one client", () => {
    expect(sharedTimeline()).toBe(sharedTimeline());
  });
});
