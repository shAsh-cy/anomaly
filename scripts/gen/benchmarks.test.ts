// node --test scripts/gen/benchmarks.test.ts
import { test } from "node:test";
import assert from "node:assert/strict";
import { compare, range } from "./benchmarks.ts";

const r = (median: number, min: number, max: number, n = 5) => ({ median, min, max, n });

void test("overlapping ranges are never a win", () => {
  assert.equal(compare(r(1, 0.9, 1.2), r(1.1, 1.15, 1.3), "adya"), "within noise");
  assert.equal(compare(r(2, 1.5, 3), r(1, 0.5, 1.5), "adya"), "within noise");
  assert.equal(compare(r(1, 0.9, 1.1), r(2, 1.8, 2.2), "adya"), "Anomaly faster (adya / Anomaly 2.00)");
  assert.equal(compare(r(3, 2.9, 3.1), r(1, 0.9, 1.1), "Elle"), "Elle faster (Anomaly / Elle 3.00)");
});

void test("too few runs or missing results are not compared", () => {
  assert.equal(compare(r(1, 1, 1, 2), r(5, 5, 5), "adya"), "too few runs (fewer than 3)");
  assert.equal(compare(null, r(1, 1, 1), "adya"), "-");
  assert.equal(compare(r(1, 1, 1), range(null), "Elle"), "-");
  assert.deepEqual(range({ median: 2, min: 1, max: 3, n: 4 }), r(2, 1, 3, 4));
  assert.equal(range({ median: 2 }), null);
});
