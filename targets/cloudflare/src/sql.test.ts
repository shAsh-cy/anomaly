import { describe, expect, it } from "vitest";
import { planMop, predWhere, weight } from "./sql";

const T = "anomaly_t0";

describe("predWhere", () => {
  it("builds inclusive bounds and the group filter in order", () => {
    expect(predWhere({})).toEqual({ sql: "1 = 1", params: [] });
    expect(predWhere({ lo: 1 })).toEqual({ sql: "attr >= ?", params: [1] });
    expect(predWhere({ lo: 1, hi: 4, grp: 2 })).toEqual({ sql: "attr >= ? AND attr <= ? AND grp = ?", params: [1, 4, 2] });
  });
});

describe("weight", () => {
  it("is exact above 2^53", () => {
    expect(weight(0)).toBe("1");
    expect(weight(64)).toBe("18446744073709551616");
  });
});

describe("planMop", () => {
  it("plans item operations with parameters only", () => {
    expect(planMop({ f: "r", tbl: 0, id: 7, out: null }, T)).toEqual({ sql: `SELECT trace FROM ${T} WHERE id = ?`, params: [7] });
    expect(planMop({ f: "ap", tbl: 0, id: 7, tok: 3 }, T).params).toEqual(["3", 7]);
    expect(planMop({ f: "mv", tbl: 0, id: 7, tok: 3, attr: -2 }, T)).toEqual({
      sql: `UPDATE ${T} SET trace = trace || ',' || ?, attr = ? WHERE id = ?`,
      params: ["3", -2, 7],
    });
    expect(planMop({ f: "ins", tbl: 0, id: 7, tok: 3, attr: 1, wbit: 2, grp: 5 }, T).params).toEqual([7, "3", 1, "4", 5]);
    expect(planMop({ f: "del", tbl: 0, id: 7, tok: 3 }, T)).toEqual({ sql: `DELETE FROM ${T} WHERE id = ?`, params: [7] });
  });
  it("plans upsert as one statement with RETURNING", () => {
    const s = planMop({ f: "ups", tbl: 0, id: 7, tok: 3, attr: 1, wbit: 0, grp: 0, out: null }, T);
    expect(s.sql).toBe(
      `INSERT INTO ${T} (id, trace, attr, w, grp) VALUES (?, ?, ?, ?, ?) ON CONFLICT (id) DO UPDATE SET trace = trace || ',' || ? RETURNING trace`,
    );
    expect(s.params).toEqual([7, "3", 1, "1", 0, "3"]);
  });
  it("plans predicate reads and aggregates", () => {
    expect(planMop({ f: "pr", tbl: 0, pred: { hi: 2 }, out: null }, T).sql).toBe(`SELECT id, trace, attr FROM ${T} WHERE attr <= ? ORDER BY id`);
    expect(planMop({ f: "agg", tbl: 0, pred: {}, func: "count", out: null }, T).sql).toBe(`SELECT COUNT(*) AS n FROM ${T} WHERE 1 = 1`);
    expect(planMop({ f: "agg", tbl: 0, pred: { grp: 1 }, func: "sum", out: null }, T)).toEqual({ sql: `SELECT w FROM ${T} WHERE grp = ?`, params: [1] });
  });
});
