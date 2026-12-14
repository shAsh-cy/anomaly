import { describe, expect, it } from "vitest";
import { validate } from "./guard";
import { opCheck, reportCheck } from "./report";
import {
  benchCheck,
  elleCheck,
  enumerationCheck,
  matrixCheck,
  plantedCheck,
  scenarioCheck,
  scenarioIndexCheck,
} from "./schemas";
import { RAW } from "../test/fixtures";

const clone = (v: unknown): Record<string, unknown> => JSON.parse(JSON.stringify(v)) as Record<string, unknown>;

describe("data file validators", () => {
  it("accept every fixture", () => {
    expect(validate(scenarioIndexCheck, RAW["scenarios/index.json"]).ok).toBe(true);
    for (const f of ["fx-predicate-miss", "fx-write-skew", "fx-realtime", "fx-clean"]) {
      expect(validate(scenarioCheck, RAW[`scenarios/${f}.json`])).toMatchObject({ ok: true });
    }
    expect(validate(matrixCheck, RAW["matrix.json"]).ok).toBe(true);
    expect(validate(plantedCheck, RAW["planted.json"]).ok).toBe(true);
    expect(validate(benchCheck, RAW["bench.json"]).ok).toBe(true);
    expect(validate(enumerationCheck, RAW["enumeration.json"]).ok).toBe(true);
    expect(validate(elleCheck, RAW["elle.json"]).ok).toBe(true);
  });

  it("reject a wrong version and missing provenance", () => {
    const m = clone(RAW["matrix.json"]);
    m.v = 2;
    expect(validate(matrixCheck, m)).toEqual({ ok: false, error: "$.v: expected one of 1" });
    const p = clone(RAW["planted.json"]);
    delete p.generated_by;
    expect(validate(plantedCheck, p).ok).toBe(false);
  });

  it("reject unsafe scenario file names and ids", () => {
    const idx = clone(RAW["scenarios/index.json"]);
    (idx.scenarios as Record<string, unknown>[])[0] = { id: "a", title: "t", summary: "s", file: "../x.json" };
    expect(validate(scenarioIndexCheck, idx)).toMatchObject({ ok: false });
    (idx.scenarios as Record<string, unknown>[])[0] = { id: "A B", title: "t", summary: "s", file: "x.json" };
    expect(validate(scenarioIndexCheck, idx)).toMatchObject({ ok: false, error: expect.stringContaining("slug") as string });
  });

  it("reject malformed reports deep inside a proof", () => {
    const s = clone(RAW["scenarios/fx-predicate-miss.json"]);
    const report = s.report as { anomalies: { edges: { proof: { candidates: unknown; rule: unknown } }[] }[] };
    const edge = report.anomalies[0]?.edges[0];
    if (edge === undefined) throw new Error("fixture");
    edge.proof.candidates = [0];
    expect(validate(reportCheck, report)).toMatchObject({ ok: false, error: expect.stringContaining("candidates") as string });
    edge.proof.candidates = null;
    edge.proof.rule = "H9";
    expect(validate(reportCheck, report).ok).toBe(false);
  });

  it("reject bad rates, statuses and results", () => {
    const e = clone(RAW["enumeration.json"]);
    (e.families as Record<string, unknown>[])[0] = { family: "a", histories: 1, oracle_inconsistent: 1, reported: 1, false_positives: 0, completeness: 1.5 };
    expect(validate(enumerationCheck, e)).toMatchObject({ ok: false, error: expect.stringContaining("rate") as string });
    const m = clone(RAW["matrix.json"]);
    (m.cells as Record<string, unknown>[])[0] = { target: "x", class: "G0", fault: "none", status: "maybe", runs: null };
    expect(validate(matrixCheck, m).ok).toBe(false);
    const p = clone(RAW["planted.json"]);
    (p.bugs as Record<string, unknown>[])[0] = { id: "x", description: "d", results: { anomaly: "yes" } };
    expect(validate(plantedCheck, p).ok).toBe(false);
    expect(validate(benchCheck, null).ok).toBe(false);
    expect(validate(elleCheck, { ...clone(RAW["elle.json"]), rows: [{ family: "d" }] }).ok).toBe(false);
  });

  it("checks every micro-operation shape", () => {
    const op = (txn: unknown[]) => ({ index: 0, process: 0, session: 0, type: "ok", time: 1, txn });
    const good = [
      { f: "r", tbl: 0, id: 1, out: [1] },
      { f: "r", tbl: 0, id: 1, lock: true, out: null },
      { f: "ap", tbl: 0, id: 1, tok: 2 },
      { f: "mv", tbl: 0, id: 1, tok: 2, attr: 3 },
      { f: "ins", tbl: 0, id: 1, tok: 2, attr: 3, wbit: 0, grp: 0 },
      { f: "del", tbl: 0, id: 1, tok: 2 },
      { f: "pr", tbl: 0, pred: { lo: 1, hi: 2, grp: 0 }, out: [{ id: 1, trace: [1], attr: 1 }] },
      { f: "agg", tbl: 0, pred: {}, func: "sum", out: "3" },
      { f: "ups", tbl: 0, id: 1, tok: 2, attr: 3, wbit: 0, grp: 0, out: null },
    ];
    expect(validate(opCheck, op(good)).ok).toBe(true);
    expect(validate(opCheck, op([{ f: "zz" }])).ok).toBe(false);
    expect(validate(opCheck, { ...op([]), type: "done" }).ok).toBe(false);
  });
});
