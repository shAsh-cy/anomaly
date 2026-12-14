import { describe, expect, it } from "vitest";
import { buildPlan, isInitRequest } from "./plan";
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
