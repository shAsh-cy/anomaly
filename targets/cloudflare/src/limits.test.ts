import { describe, expect, it } from "vitest";
import { bodyLengthOk, MAX_BODY_BYTES } from "./limits";

describe("bodyLengthOk", () => {
  it("accepts sizes within the cap", () => {
    expect(bodyLengthOk("0")).toBe(true);
    expect(bodyLengthOk(String(MAX_BODY_BYTES))).toBe(true);
  });
  it("rejects missing, oversized and malformed lengths", () => {
    expect(bodyLengthOk(null)).toBe(false);
    expect(bodyLengthOk(String(MAX_BODY_BYTES + 1))).toBe(false);
    expect(bodyLengthOk("1.5")).toBe(false);
    expect(bodyLengthOk("-1")).toBe(false);
  });
});
