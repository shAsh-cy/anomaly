import { describe, expect, it } from "vitest";
import { take, type Bucket } from "./bucket";

function run(times: number[], rate: number): boolean[] {
  let b: Bucket | undefined;
  return times.map((t) => {
    const r = take(b, t, rate);
    b = r.next;
    return r.ok;
  });
}

describe("take", () => {
  it("allows a burst of `rate` and then refuses", () => {
    expect(run([0, 0, 0, 0, 0, 0], 5)).toEqual([true, true, true, true, true, false]);
  });
  it("refills at `rate` per second", () => {
    expect(run([0, 0, 0, 100, 200, 600], 2)).toEqual([true, true, false, false, false, true]);
  });
  it("caps refill at the bucket size", () => {
    expect(run([0, 10_000, 10_000, 10_000], 2)).toEqual([true, true, true, false]);
  });
  it("ignores clocks that go backwards", () => {
    expect(run([1000, 0], 1)).toEqual([true, false]);
  });
});
