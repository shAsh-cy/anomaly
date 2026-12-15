// node --test scripts/gen/validate.test.ts
import { test } from "node:test";
import assert from "node:assert/strict";
import { CHECKS, scenarioCheck } from "./validate.ts";
import { base } from "./matrix.ts";
import { pct, table } from "./lib.ts";

const meta = { v: 1, generated_by: "x", generated_at: "2026-01-01T00:00:00Z" };

void test("accepts good shapes and rejects bad ones", () => {
  const planted = CHECKS["planted.json"];
  assert.ok(planted);
  planted({ ...meta, checkers: ["anomaly"], bugs: [{ id: "B1", description: "d", results: { anomaly: "detected" } }] }, "p");
  assert.throws(() => { planted({ ...meta, checkers: [], bugs: [{ id: "B1", description: "d", results: { anomaly: "yes" } }] }, "p"); });
  const bench = CHECKS["bench.json"];
  assert.ok(bench);
  bench({ ...meta, machine: "m", rows: [{ checker: "a", workload: "d-1", ops: 2, seconds: null, ops_per_sec: null }] }, "b");
  assert.throws(() => { bench({ ...meta, machine: "m", rows: [{ checker: "a", workload: "d", ops: -1, seconds: 1, ops_per_sec: 1 }] }, "b"); });
  const en = CHECKS["enumeration.json"];
  assert.ok(en);
  assert.throws(() => { en({ ...meta, bounds: [], families: [{ family: "a", histories: 1, oracle_inconsistent: 1, reported: 1, false_positives: 0, completeness: 2 }] }, "e"); });
  assert.throws(() => { scenarioCheck({ ...meta, id: "Bad Id" }, "s"); });
});

void test("helpers", () => {
  assert.equal(base("G-single-realtime"), "G-single");
  assert.equal(base("G2"), "G2");
  assert.equal(pct(1, 4), "25.0%");
  assert.equal(pct(1, 0), "n/a");
  assert.equal(table(["a"], [["1"]]), "| a |\n| --- |\n| 1 |\n");
});
