import { describe, expect, it } from "vitest";
import { CorruptRow, fillOut, parseTrace, sumWeights } from "./results";
import type { Row } from "./types";

describe("parseTrace", () => {
  it("parses comma-separated tokens", () => {
    expect(parseTrace("1")).toEqual([1]);
    expect(parseTrace("0,22,9007199254740991")).toEqual([0, 22, 9007199254740991]);
  });
  it.each([5, null, "", "1,,2", "01", "1.0", "-1", "9007199254740993", "1e3"])("rejects %j", (v) => {
    expect(() => parseTrace(v)).toThrow(CorruptRow);
  });
});

describe("sumWeights", () => {
  it("sums powers of two exactly beyond 2^53", () => {
    expect(sumWeights([])).toBe("0");
    expect(sumWeights([{ w: "1" }, { w: "4611686018427387904" }, { w: "9007199254740992" }])).toBe("4620693217682128897");
  });
  it.each<Row>([{ w: 1 }, { w: "0" }, { w: "x" }, {}])("rejects %j", (r) => {
    expect(() => sumWeights([r])).toThrow(CorruptRow);
  });
});

describe("fillOut", () => {
  it("fills item reads, empty when no row", () => {
    expect(fillOut({ f: "r", tbl: 0, id: 1, out: null }, [{ trace: "1,2" }])).toEqual({ f: "r", tbl: 0, id: 1, out: [1, 2] });
    expect(fillOut({ f: "r", tbl: 0, id: 1, lock: true, out: null }, [])).toEqual({ f: "r", tbl: 0, id: 1, lock: true, out: [] });
  });
  it("fills upserts from RETURNING and requires one row", () => {
    const m = { f: "ups", tbl: 0, id: 1, tok: 3, attr: 0, wbit: 0, grp: 0, out: null } as const;
    expect(fillOut(m, [{ trace: "1,3" }])).toEqual({ ...m, out: [1, 3] });
    expect(() => fillOut(m, [])).toThrow(CorruptRow);
  });
  it("fills predicate reads and aggregates", () => {
    expect(fillOut({ f: "pr", tbl: 0, pred: {}, out: null }, [{ id: 1, trace: "4", attr: -3 }])).toEqual({
      f: "pr", tbl: 0, pred: {}, out: [{ id: 1, trace: [4], attr: -3 }],
    });
    expect(() => fillOut({ f: "pr", tbl: 0, pred: {}, out: null }, [{ id: "1", trace: "4", attr: 0 }])).toThrow(CorruptRow);
    expect(fillOut({ f: "agg", tbl: 0, pred: { grp: 0 }, func: "count", out: null }, [{ n: 3 }])).toMatchObject({ out: "3" });
    expect(() => fillOut({ f: "agg", tbl: 0, pred: { grp: 0 }, func: "count", out: null }, [])).toThrow(CorruptRow);
    expect(fillOut({ f: "agg", tbl: 0, pred: { grp: 0 }, func: "sum", out: null }, [{ w: "2" }, { w: "4" }])).toMatchObject({ out: "6" });
  });
  it("echoes writes unchanged", () => {
    const m = { f: "ap", tbl: 0, id: 1, tok: 2 } as const;
    expect(fillOut(m, [])).toEqual(m);
  });
});
