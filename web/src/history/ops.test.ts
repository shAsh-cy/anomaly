import { describe, expect, it } from "vitest";
import { excerpt, referencedOps, reportOps } from "./ops";
import { anomalyOf, SCENARIOS } from "../test/fixtures";

describe("history excerpts", () => {
  it("collects the operations an anomaly refers to", () => {
    expect([...referencedOps(anomalyOf(SCENARIOS.miss))].sort()).toEqual([4, 5, 6, 7]);
    expect([...reportOps(SCENARIOS.miss.report)].sort()).toEqual([4, 5, 6, 7]);
    expect(reportOps(SCENARIOS.clean.report).size).toBe(0);
  });

  it("reads the header and only the needed operations", () => {
    const ex = excerpt(SCENARIOS.miss.history, new Set([5, 7]));
    expect(ex.header?.tables).toEqual(["t0"]);
    expect([...ex.ops.keys()]).toEqual([5, 7]);
    expect(ex.ops.get(7)?.type).toBe("ok");
  });

  it("skips blank and malformed lines and tolerates a bad header", () => {
    const text = '\n{"nope":1}\n\n{"index":0,"process":0,"session":0,"type":"ok","time":1,"txn":[]}\n{"index":1, broken\n';
    const ex = excerpt(text, new Set([0, 1]));
    expect(ex.header).toBeNull();
    expect([...ex.ops.keys()]).toEqual([0]);
    expect(excerpt("", new Set()).header).toBeNull();
    expect(excerpt("not json", new Set()).header).toBeNull();
  });
});
