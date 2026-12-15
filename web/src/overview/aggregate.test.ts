// @vitest-environment node
import { describe, expect, it } from "vitest";
import { aggregate, binOf, CELL, laneCount, laneOf, laneRange, lowerBound, openTxns, overlapping, pick } from "./aggregate";
import { parseColumns } from "./columns";
import { jsonl } from "./testHistory";

const parsed = parseColumns(
  jsonl([
    { process: 0, session: 0, start: 0, end: 10 },
    { process: 1, session: 1, start: 20, end: 30, type: "fail" },
    { process: 2, session: 2, start: 40, end: 99, type: "info" },
    { process: 3, session: 3, start: 60 },
    { process: 0, session: 0, start: 70, end: 80 },
  ]),
);
if (!parsed.ok) throw new Error("fixture");
const c = parsed.columns;

const cell = (g: ReturnType<typeof aggregate>, lane: number, bin: number): number[] =>
  [...g.cells.subarray((lane * g.bins + bin) * CELL, (lane * g.bins + bin + 1) * CELL)];

describe("lanes", () => {
  it("groups keys into lanes and back", () => {
    expect(laneCount(3, 10)).toBe(3);
    expect(laneCount(3000, 12.7)).toBe(12);
    expect(laneCount(0, 5)).toBe(1);
    expect(laneOf(2, 3, 10)).toBe(2);
    expect(laneOf(2999, 3000, 12)).toBe(11);
    for (let lane = 0; lane < 12; lane++) {
      const [a, b] = laneRange(lane, 3000, 12);
      expect(laneOf(a, 3000, 12)).toBe(lane);
      expect(laneOf(b, 3000, 12)).toBe(lane);
      expect(laneOf(b + 1, 3000, 12)).not.toBe(lane);
    }
    expect(laneRange(1, 3, 5)).toEqual([1, 1]);
  });

  it("maps times to columns", () => {
    expect(binOf(0, 0, 100, 10)).toBe(0);
    expect(binOf(100, 0, 100, 10)).toBe(9);
    expect(binOf(-5, 0, 100, 10)).toBe(0);
    expect(binOf(5, 5, 5, 10)).toBe(0);
  });
});

describe("aggregation", () => {
  it("counts operations and outcomes per lane and column", () => {
    const g = aggregate(c, { t0: 0, t1: 99, bins: 10, maxLanes: 10, by: "session" });
    expect([g.lanes, g.keys, g.bins]).toEqual([4, 4, 10]);
    expect(cell(g, 0, 0)).toEqual([1, 0, 0, 0]);
    expect(cell(g, 0, 1)).toEqual([1, 1, 0, 0]);
    expect(cell(g, 1, 3)).toEqual([1, 0, 1, 0]);
    expect(cell(g, 2, 9)).toEqual([1, 0, 0, 1]);
    expect(g.max).toBe(1);
    let total = 0;
    for (let i = 0; i < g.cells.length; i += CELL) total += g.cells[i] ?? 0;
    expect(total).toBe(c.n);
  });

  it("groups lanes, aggregates by process and drops operations outside the range", () => {
    const g = aggregate(c, { t0: 15, t1: 65, bins: 5, maxLanes: 2, by: "process" });
    expect([g.lanes, g.keys]).toEqual([2, 4]);
    let total = 0;
    for (let i = 0; i < g.cells.length; i += CELL) total += g.cells[i] ?? 0;
    expect(total).toBe(4);
    const flat = aggregate(c, { t0: 5, t1: 5, bins: 0, maxLanes: 0, by: "session" });
    expect([flat.bins, flat.lanes]).toEqual([1, 1]);
  });
});

describe("window query", () => {
  const open = openTxns(c.txns);

  it("finds transactions overlapping a window, including open ones", () => {
    expect([...open]).toEqual([3]);
    expect(lowerBound(c.txns.start, 40)).toBe(2);
    expect(overlapping(c.txns, open, 25, 45, 10)).toEqual([1, 2]);
    expect(overlapping(c.txns, open, 65, 75, 10)).toEqual([2, 3, 4]);
    expect(overlapping(c.txns, open, 100, 200, 10)).toEqual([3]);
  });

  it("returns null over the cap", () => {
    expect(overlapping(c.txns, open, 0, 100, 2)).toBeNull();
    expect(overlapping(c.txns, open, 100, 200, 0)).toBeNull();
  });

  it("picks columns and maps ranks back to ids", () => {
    const w = pick(c.txns, [1, 3], Uint32Array.from([10, 11, 12, 13]), Uint32Array.from([20, 21, 22, 23]));
    expect(w.n).toBe(2);
    expect([...w.session]).toEqual([11, 13]);
    expect([...w.process]).toEqual([21, 23]);
    expect(Number.isNaN(w.end[1] ?? 0)).toBe(true);
  });
});
