import { describe, expect, it } from "vitest";
import type { Justification } from "../gen/types";
import { boundIndex, isPredicateEdge, ribbon } from "./ribbon";
import { cellRuns, cellStatus, STATUS_TEXT } from "./matrix";
import { anomalyOf, RAW, SCENARIOS } from "../test/fixtures";
import { validate } from "../data/guard";
import { matrixCheck } from "../data/schemas";

const proof = (anomalyOf(SCENARIOS.miss).edges[0]?.proof ?? null) as Justification;

describe("predicate ribbon cells", () => {
  it("reads matches, interval and bound from the proof", () => {
    const r = ribbon(proof);
    expect(r.cells.map((c) => c.name)).toEqual(["absent", "11", "12", "13"]);
    expect(r.cells.map((c) => c.match)).toEqual(["does not match", "does not match", "does not match", "matches"]);
    expect(r.cells.map((c) => c.candidate)).toEqual([true, true, true, false]);
    expect(r.cells.map((c) => c.bound)).toEqual([null, null, null, "H4-hi"]);
    expect(r.boundIndex).toBe(3);
    expect(r.cells[3]?.writer).toBe(3);
  });

  it("marks the lower bound for H4-lo and the observed version", () => {
    const lo = { ...proof, rule: "H4-lo" as const, observed: 1 };
    expect(boundIndex(lo)).toBe(0);
    const r = ribbon(lo);
    expect(r.cells[0]?.bound).toBe("H4-lo");
    expect(r.cells[1]?.observed).toBe(true);
  });

  it("has no bound for other rules or a final candidate", () => {
    expect(boundIndex({ ...proof, rule: "H1" })).toBeNull();
    expect(boundIndex({ ...proof, candidates: null })).toBeNull();
    expect(boundIndex({ ...proof, candidates: [0, 3] })).toBeNull();
    const unknown = ribbon({ ...proof, versions: [{ token: 1, tombstone: false, attr: null, sat: null, writer: null }] });
    expect(unknown.cells[0]?.match).toBe("unknown");
  });

  it("recognises predicate edges", () => {
    const [a, b] = anomalyOf(SCENARIOS.miss).edges;
    expect(a !== undefined && isPredicateEdge(a)).toBe(true);
    expect(b !== undefined && isPredicateEdge(b)).toBe(false);
  });
});

describe("matrix cells", () => {
  const m = validate(matrixCheck, RAW["matrix.json"]);
  if (!m.ok) throw new Error(m.error);
  it("reads statuses and runs, defaulting to not run", () => {
    expect(cellStatus(m.value, "refdb-si", "G2", "none")).toBe("detected");
    expect(cellRuns(m.value, "refdb-si", "G2", "none")).toBe(3);
    expect(cellStatus(m.value, "refdb-si", "G2", "partition")).toBe("not-run");
    expect(cellRuns(m.value, "pg-rr", "G2", "partition")).toBeNull();
  });

  it("always shows hosted targets as not run", () => {
    expect(cellStatus(m.value, "hosted-x", "G2", "none")).toBe("not-run");
    expect(cellRuns(m.value, "hosted-x", "G2", "none")).toBeNull();
    expect(STATUS_TEXT["not-run"]).toBe("not run");
  });
});
