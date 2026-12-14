import { describe, expect, it } from "vitest";
import { MAX_MOPS, MAX_WBIT } from "./limits";
import { parseAllowlist } from "./tables";
import { validateMop, validateRequest } from "./validate";

const allow = parseAllowlist("anomaly_t0,anomaly_t0_ix");

function req(over: Record<string, unknown> = {}): Record<string, unknown> {
  return {
    backend: "do",
    tables: ["anomaly_t0"],
    txn: [{ f: "r", tbl: 0, id: 1, out: null }],
    bookmark: null,
    level: "serializable",
    ...over,
  };
}

const valid: unknown[] = [
  { f: "r", tbl: 0, id: 1, out: null },
  { f: "r", tbl: 0, id: 1, lock: true, out: null },
  { f: "ap", tbl: 0, id: 1, tok: 2 },
  { f: "mv", tbl: 0, id: 1, tok: 2, attr: -5 },
  { f: "ins", tbl: 0, id: 1, tok: 2, attr: 0, wbit: MAX_WBIT, grp: -32768 },
  { f: "del", tbl: 0, id: 1, tok: 2 },
  { f: "pr", tbl: 0, pred: {}, out: null },
  { f: "pr", tbl: 0, pred: { lo: -1, hi: 2, grp: 32767 }, lock: false, out: null },
  { f: "agg", tbl: 0, pred: { hi: 3 }, func: "sum", out: null },
  { f: "agg", tbl: 0, pred: { grp: 1 }, func: "count", out: null },
  { f: "ups", tbl: 0, id: Number.MAX_SAFE_INTEGER, tok: 0, attr: 1, wbit: 0, grp: 0, out: null },
];

const invalid: unknown[] = [
  null,
  [],
  "r",
  { f: "zz", tbl: 0 },
  { f: "toString", tbl: 0 },
  { tbl: 0, id: 1, out: null },
  { f: "r", tbl: 0, id: 1 },
  { f: "r", tbl: 0, id: 1, out: [1] },
  { f: "r", tbl: 0, id: 1, out: null, extra: 1 },
  { f: "r", tbl: 1, id: 1, out: null },
  { f: "r", tbl: -1, id: 1, out: null },
  { f: "r", tbl: 0, id: -1, out: null },
  { f: "r", tbl: 0, id: 1.5, out: null },
  { f: "r", tbl: 0, id: "1", out: null },
  { f: "r", tbl: 0, id: Number.MAX_SAFE_INTEGER + 1, out: null },
  { f: "r", tbl: 0, id: 1, lock: 1, out: null },
  { f: "ap", tbl: 0, id: 1, tok: -2 },
  { f: "ins", tbl: 0, id: 1, tok: 2, attr: 0, wbit: MAX_WBIT + 1, grp: 0 },
  { f: "ins", tbl: 0, id: 1, tok: 2, attr: 0, wbit: 0, grp: 32768 },
  { f: "pr", tbl: 0, pred: { lo: 0, x: 1 }, out: null },
  { f: "pr", tbl: 0, pred: [], out: null },
  { f: "pr", tbl: 0, pred: { lo: 0.5 }, out: null },
  { f: "agg", tbl: 0, pred: {}, func: "max", out: null },
  { f: "agg", tbl: 0, pred: { grp: 40000 }, func: "count", out: null },
];

describe("validateMop", () => {
  it.each(valid)("accepts %j", (m) => {
    expect(validateMop(m, 1)).toEqual(m);
  });
  it.each(invalid)("rejects %j", (m) => {
    expect(() => validateMop(m, 1)).toThrow();
  });
  it("rejects an own __proto__ key", () => {
    expect(() => validateMop(JSON.parse('{"f":"del","tbl":0,"id":1,"tok":2,"__proto__":{}}'), 1)).toThrow();
  });
});

describe("validateRequest", () => {
  it("accepts a well-formed request", () => {
    expect(validateRequest(req({ bookmark: "b1" }), allow)).toEqual({
      backend: "do",
      tables: ["anomaly_t0"],
      txn: [{ f: "r", tbl: 0, id: 1, out: null }],
      bookmark: "b1",
      level: "serializable",
    });
  });
  it("keeps any level string for the handler to judge", () => {
    expect(validateRequest(req({ level: "read-committed" }), allow)?.level).toBe("read-committed");
  });
  it.each([
    ["non-object", 5],
    ["unknown field", req({ x: 1 })],
    ["missing field", (() => { const r = req(); delete r.bookmark; return r; })()],
    ["bad backend", req({ backend: "pg" })],
    ["empty tables", req({ tables: [] })],
    ["tables not array", req({ tables: "anomaly_t0" })],
    ["table not allowlisted", req({ tables: ["anomaly_t9"] })],
    ["table pattern", req({ tables: ["t0; DROP TABLE x"] })],
    ["table type", req({ tables: [1] })],
    ["empty txn", req({ txn: [] })],
    ["txn too long", req({ txn: Array.from({ length: MAX_MOPS + 1 }, () => ({ f: "r", tbl: 0, id: 1, out: null })) })],
    ["bad mop", req({ txn: [{ f: "r", tbl: 1, id: 1, out: null }] })],
    ["bookmark type", req({ bookmark: 3 })],
    ["empty bookmark", req({ bookmark: "" })],
    ["null level", req({ level: null })],
    ["long level", req({ level: "x".repeat(2000) })],
  ])("rejects %s", (_name, body) => {
    expect(validateRequest(body, allow)).toBeNull();
  });
  it("rethrows unexpected errors", () => {
    const evil = new Proxy({}, { ownKeys: () => { throw new TypeError("boom"); } });
    expect(() => validateRequest(evil, allow)).toThrow(TypeError);
  });
});
