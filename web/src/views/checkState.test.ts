import { describe, expect, it } from "vitest";
import type { CheckResult } from "../worker/protocol";
import { type CheckEvent, type CheckState, reduce } from "./checkState";
import { SCENARIOS } from "../test/fixtures";

const result = (over: Partial<CheckResult["report"]> = {}): CheckResult => ({
  report: { ...SCENARIOS.miss.report, ...over },
  timing: { checkMs: 1, checkNumber: 1 },
  tables: ["t0"],
  ops: [],
});
const run = (events: CheckEvent[], from: CheckState = { kind: "empty" }): CheckState => events.reduce(reduce, from);
const select: CheckEvent = { type: "select", name: "h.jsonl", size: 10, cap: 100 };

describe("check view state machine", () => {
  it("goes from empty to loading to progress to anomalies", () => {
    expect(run([select])).toEqual({ kind: "loading", name: "h.jsonl", size: 10 });
    expect(run([select, { type: "progress", stage: "reading", loaded: 5, total: 10 }])).toEqual({
      kind: "progress",
      name: "h.jsonl",
      stage: "reading",
      loaded: 5,
      total: 10,
    });
    const done = run([select, { type: "progress", stage: "checking", loaded: 10, total: 10 }, { type: "result", result: result() }]);
    expect(done.kind).toBe("anomalies");
  });

  it("distinguishes no anomalies and an exhausted budget", () => {
    expect(run([select, { type: "result", result: result({ anomalies: [] }) }]).kind).toBe("no-anomalies");
    expect(run([select, { type: "result", result: result({ budget_exhausted: true }) }]).kind).toBe("budget-exhausted");
  });

  it("refuses files over the cap without starting", () => {
    expect(run([{ type: "select", name: "big", size: 101, cap: 100 }])).toEqual({ kind: "too-large", name: "big", size: 101, cap: 100 });
  });

  it("maps worker errors to states", () => {
    const err = (kind: "malformed" | "too-large" | "limit" | "unsupported" | "unavailable" | "internal") =>
      run([select, { type: "error", error: { kind, line: 3, message: "m" } }]);
    expect(err("malformed")).toEqual({ kind: "malformed", name: "h.jsonl", line: 3, message: "m" });
    expect(err("internal").kind).toBe("malformed");
    expect(err("limit")).toEqual({ kind: "limit", name: "h.jsonl", line: 3, message: "m" });
    expect(err("unsupported")).toEqual({ kind: "unsupported", name: "h.jsonl", message: "m" });
    expect(err("unavailable")).toEqual({ kind: "wasm-unavailable", message: "m" });
    expect(err("too-large")).toEqual({ kind: "too-large", name: "h.jsonl", size: 10, cap: null });
    const fromProgress = run([select, { type: "progress", stage: "reading", loaded: 1, total: 7 }, { type: "error", error: { kind: "too-large", line: 0, message: "" } }]);
    expect(fromProgress).toMatchObject({ size: 7 });
  });

  it("ignores late worker messages when idle", () => {
    const idle: CheckState = { kind: "empty" };
    expect(reduce(idle, { type: "progress", stage: "reading", loaded: 1, total: 2 })).toBe(idle);
    expect(reduce(idle, { type: "result", result: result() })).toBe(idle);
    expect(reduce(idle, { type: "error", error: { kind: "malformed", line: 1, message: "" } })).toBe(idle);
  });

  it("cancels and resets to empty", () => {
    expect(run([select, { type: "cancel" }])).toEqual({ kind: "empty" });
    expect(run([select, { type: "reset" }])).toEqual({ kind: "empty" });
  });

  it("stays unavailable once WASM failed, until reset", () => {
    const down = run([{ type: "wasm-unavailable", message: "no" }]);
    expect(reduce(down, select)).toBe(down);
    expect(reduce(down, { type: "reset" })).toEqual({ kind: "empty" });
  });
});
