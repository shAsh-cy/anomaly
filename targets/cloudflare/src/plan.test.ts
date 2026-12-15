import { describe, expect, it } from "vitest";
import { buildPlan, isInitRequest, writtenRows } from "./plan";
import type { Mop, TxnRequest } from "./types";

const insZero: Mop = { f: "ins", tbl: 0, id: 0, tok: 0, attr: 0, wbit: 0, grp: 0 };

function req(tables: string[], txn: Mop[]): TxnRequest {
  return { backend: "do", tables, txn, bookmark: null, level: "serializable" };
}

describe("isInitRequest", () => {
  it("is exactly one ins of id 0 into the sentinel", () => {
    expect(isInitRequest(req(["anomaly_sentinel"], [insZero]))).toBe(true);
    expect(isInitRequest(req(["anomaly_t0", "anomaly_sentinel"], [{ ...insZero, tbl: 1 }]))).toBe(true);
    expect(isInitRequest(req(["anomaly_t0"], [insZero]))).toBe(false);
    expect(isInitRequest(req(["anomaly_sentinel"], [{ ...insZero, id: 1 }]))).toBe(false);
    expect(isInitRequest(req(["anomaly_sentinel"], [insZero, insZero]))).toBe(false);
    expect(isInitRequest(req(["anomaly_sentinel"], [{ f: "r", tbl: 0, id: 0, out: null }]))).toBe(false);
  });
});

describe("buildPlan", () => {
  it("creates the sentinel first only for init requests", () => {
    const init = buildPlan(req(["anomaly_t0_ix", "anomaly_sentinel"], [{ ...insZero, tbl: 1 }]));
    expect(init.requireSentinel).toBe(false);
    expect(init.ddl).toBe(3);
    expect(init.stmts[0]?.sql).toContain("CREATE TABLE IF NOT EXISTS anomaly_sentinel ");
    const other = buildPlan(req(["anomaly_sentinel", "anomaly_t0"], [{ f: "r", tbl: 0, id: 0, out: null }]));
    expect(other.requireSentinel).toBe(true);
    expect(other.ddl).toBe(1);
    expect(other.stmts.some((s) => s.sql.includes("CREATE TABLE IF NOT EXISTS anomaly_sentinel"))).toBe(false);
  });
});

describe("quota cost", () => {
  it("charges one row per write, two on indexed tables, and the init DDL", () => {
    const t = ["anomaly_t0", "anomaly_t0_ix"];
    const txn: Mop[] = [
      { f: "r", tbl: 0, id: 1, out: null },
      { f: "ap", tbl: 0, id: 1, tok: 1 },
      { f: "mv", tbl: 1, id: 1, tok: 2, attr: 1 },
      { f: "del", tbl: 1, id: 2, tok: 3 },
      { f: "ups", tbl: 0, id: 3, tok: 4, attr: 0, wbit: 0, grp: 0, out: null },
      { f: "pr", tbl: 1, pred: {}, out: null },
      { f: "agg", tbl: 0, pred: { grp: 0 }, func: "count", out: null },
    ];
    expect(writtenRows(req(t, txn))).toBe(6);
    const p = buildPlan(req(t, txn));
    expect(p.rowsWritten).toBe(6);
    expect(p.readOnly).toBe(false);
    const read = buildPlan(req(t, [{ f: "r", tbl: 0, id: 1, out: null }]));
    expect(read).toMatchObject({ readOnly: true, rowsWritten: 0 });
    const init = buildPlan(req(["anomaly_t0_ix", "anomaly_sentinel"], [{ ...insZero, tbl: 1 }]));
    expect(init.rowsWritten).toBe(1 + 3);
  });
});
