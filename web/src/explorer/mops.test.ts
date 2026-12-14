import { describe, expect, it } from "vitest";
import type { Op } from "../gen/types";
import { edgeFamily, edgeStyle, lineFor } from "./edges";
import { mopText, txnMops } from "./mops";

describe("micro-operation text", () => {
  it("formats every kind", () => {
    expect(mopText({ f: "r", tbl: 0, id: 1, out: [1, 2] })).toBe("r 1 [1 2]");
    expect(mopText({ f: "r", tbl: 0, id: 1, lock: true, out: null })).toBe("fu 1 ?");
    expect(mopText({ f: "ap", tbl: 0, id: 1, tok: 3 })).toBe("ap 1 3");
    expect(mopText({ f: "mv", tbl: 0, id: 1, tok: 3, attr: 4 })).toBe("mv 1 3 attr=4");
    expect(mopText({ f: "ins", tbl: 0, id: 1, tok: 3, attr: 4, wbit: 0, grp: 0 })).toBe("ins 1 3 attr=4");
    expect(mopText({ f: "del", tbl: 0, id: 1, tok: 3 })).toBe("del 1 3");
    expect(mopText({ f: "pr", tbl: 0, pred: { lo: 2 }, out: [{ id: 5, trace: [1], attr: 3 }] })).toBe("pr attr >= 2 {5}");
    expect(mopText({ f: "pr", tbl: 0, pred: { lo: 2 }, out: null })).toBe("pr attr >= 2 ?");
    expect(mopText({ f: "agg", tbl: 0, pred: { hi: 2 }, func: "count", out: "4" })).toBe("count attr <= 2 = 4");
    expect(mopText({ f: "agg", tbl: 0, pred: {}, func: "sum", out: null })).toBe("sum any attr = ?");
    expect(mopText({ f: "ups", tbl: 0, id: 1, tok: 3, attr: 0, wbit: 0, grp: 0, out: [3] })).toBe("ups 1 3 [3]");
  });

  it("prefers the completion's micro-operations", () => {
    const inv: Op = { index: 0, process: 0, session: 0, type: "invoke", time: 0, txn: [{ f: "r", tbl: 0, id: 1, out: null }] };
    const ok: Op = { ...inv, index: 1, type: "ok", txn: [{ f: "r", tbl: 0, id: 1, out: [1] }] };
    expect(txnMops(inv, ok)).toBe(ok.txn);
    expect(txnMops(inv, { ...ok, txn: [] })).toBe(inv.txn);
    expect(txnMops(undefined, undefined)).toEqual([]);
  });
});

describe("edge encoding", () => {
  it("pairs every colour with a label and a line style", () => {
    expect(edgeFamily("realtime")).toBe("order");
    expect(edgeStyle({ kind: "rw", source: "predicate" })).toMatchObject({ family: "rw", label: "rw predicate", lineName: "dotted line" });
    expect(edgeStyle({ kind: "ww", source: "item" })).toMatchObject({ label: "ww item", dash: "", colorVar: "var(--edge-ww)" });
    expect(edgeStyle({ kind: "session", source: "order" }).label).toBe("session");
    const dashes = new Set(["ww", "wr", "rw", "order"].map((f) => lineFor(f as "ww").dash));
    expect(dashes.size).toBe(4);
  });
});
