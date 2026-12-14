import { describe, expect, it } from "vitest";
import { bodyLengthOk, DEFAULT_RATE_PER_SEC, MAX_BODY_BYTES, parseRate } from "./limits";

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

describe("parseRate", () => {
  it("parses valid rates and falls back to the default otherwise", () => {
    expect(parseRate("12")).toBe(12);
    expect(parseRate(undefined)).toBe(DEFAULT_RATE_PER_SEC);
    expect(parseRate("0")).toBe(DEFAULT_RATE_PER_SEC);
    expect(parseRate("5000")).toBe(DEFAULT_RATE_PER_SEC);
    expect(parseRate("1e3")).toBe(DEFAULT_RATE_PER_SEC);
    expect(parseRate("-1")).toBe(DEFAULT_RATE_PER_SEC);
  });
});
