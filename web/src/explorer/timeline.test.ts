import { describe, expect, it } from "vitest";
import type { Op, TxnRef } from "../gen/types";
import { barsFrom, hitBar, layoutTimeline, marksFrom, niceStep, type TimelineBarInput } from "./timeline";

const op = (index: number, time: number, type: Op["type"] = "ok"): Op => ({ index, process: 0, session: 0, type, time, txn: [] });
const txns: TxnRef[] = [
  { txn: 1, process: 0, session: 5, invoke: 0, complete: 2 },
  { txn: 2, process: 1, session: 5, invoke: 1, complete: null },
];
const ops = new Map<number, Op>([
  [0, op(0, 1000, "invoke")],
  [1, op(1, 1500, "invoke")],
  [2, op(2, 3000, "info")],
]);

describe("timeline layout", () => {
  it("builds bars from transactions and operations", () => {
    expect(barsFrom(txns, ops)).toEqual([
      { id: 0, txn: 1, process: 0, session: 5, start: 1000, end: 3000, outcome: "info" },
      { id: 1, txn: 2, process: 1, session: 5, start: 1500, end: null, outcome: null },
    ]);
  });

  it("maps cited operations to marks on their transaction", () => {
    expect(marksFrom([2, 1, 99], txns, ops)).toEqual([
      { op: 2, time: 3000, txn: 1 },
      { op: 1, time: 1500, txn: 2 },
    ]);
  });

  it("places one lane per process with bars in time order", () => {
    const l = layoutTimeline(barsFrom(txns, ops), [], { width: 600, height: 122, laneMode: "process", gutter: 100, axis: 22 });
    expect(l.lanes.map((x) => x.label)).toEqual(["process 0", "process 1"]);
    expect(l.lanes[1]?.y).toBe(50);
    const [a, b] = l.bars;
    if (a === undefined || b === undefined) throw new Error("bars");
    expect(a.x0).toBeGreaterThanOrEqual(100);
    expect(a.x0).toBeLessThan(b.x0);
    expect(a.open).toBe(false);
    expect(b.open).toBe(true);
    expect(b.x1).toBeLessThanOrEqual(600);
    expect(l.domain[0]).toBeLessThan(1000);
    expect(l.domain[1]).toBeGreaterThan(3000);
  });

  it("merges lanes by session", () => {
    const l = layoutTimeline(barsFrom(txns, ops), [], { width: 600, height: 100, laneMode: "session" });
    expect(l.lanes).toHaveLength(1);
    expect(l.lanes[0]?.label).toBe("session 5");
    expect(l.bars.every((b) => b.lane === 0)).toBe(true);
  });

  it("draws marks within their lane, or across all lanes when unowned", () => {
    const l = layoutTimeline(barsFrom(txns, ops), [{ op: 2, time: 3000, txn: 1 }, { op: 9, time: 2000, txn: null }], {
      width: 600,
      height: 122,
      laneMode: "process",
    });
    expect(l.marks[0]?.y0).toBe(2);
    expect(l.marks[0]?.y1).toBe(48);
    expect(l.marks[1]?.y0).toBe(0);
    expect(l.marks[1]?.y1).toBe(100);
  });

  it("labels ticks relative to the first event", () => {
    const l = layoutTimeline(barsFrom(txns, ops), [], { width: 800, height: 100, laneMode: "process" });
    expect(l.ticks[0]?.label).toBe("0");
    expect(l.ticks[1]?.label).toMatch(/^\+\d/);
    for (let i = 1; i < l.ticks.length; i++) expect(l.ticks[i]?.x).toBeGreaterThan(l.ticks[i - 1]?.x ?? 0);
  });

  it("handles empty input and a single instant", () => {
    expect(layoutTimeline([], [], { width: 100, height: 100, laneMode: "process" }).bars).toEqual([]);
    const one: TimelineBarInput[] = [{ id: 0, txn: 0, process: 0, session: 0, start: 5, end: 5, outcome: "ok" }];
    const l = layoutTimeline(one, [], { width: 300, height: 100, laneMode: "process" });
    expect(l.bars[0]?.x1).toBeGreaterThan(l.bars[0]?.x0 ?? 0);
    const unknown: TimelineBarInput[] = [{ id: 0, txn: 0, process: 0, session: 0, start: null, end: 5, outcome: "ok" }];
    expect(layoutTimeline(unknown, [], { width: 300, height: 100, laneMode: "process" }).bars).toEqual([]);
  });

  it("picks round tick steps", () => {
    expect(niceStep(1000, 5)).toBe(200);
    expect(niceStep(9, 3)).toBe(5);
    expect(niceStep(80, 1)).toBe(100);
    expect(niceStep(0, 3)).toBe(1);
  });

  it("finds the bar under a point", () => {
    const l = layoutTimeline(barsFrom(txns, ops), [], { width: 600, height: 122, laneMode: "process" });
    const b = l.bars[0];
    if (b === undefined) throw new Error("bar");
    expect(hitBar(l, (b.x0 + b.x1) / 2, b.y + 1)?.txn).toBe(1);
    expect(hitBar(l, 1, 1)).toBeNull();
  });
});
