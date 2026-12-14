import { describe, expect, it } from "vitest";
import { formatNanos } from "./format";

describe("formatNanos", () => {
  it("picks a unit", () => {
    expect(formatNanos(12)).toBe("12 ns");
    expect(formatNanos(1_500)).toBe("1.5 us");
    expect(formatNanos(2_500_000)).toBe("2.5 ms");
    expect(formatNanos(3_000_000_000)).toBe("3.00 s");
  });
});
