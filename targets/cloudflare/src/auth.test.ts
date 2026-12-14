import { describe, expect, it } from "vitest";
import { authorize, bearerToken, constantTimeEqual, hex, sha256 } from "./auth";

describe("bearerToken", () => {
  it("extracts a printable token", () => {
    expect(bearerToken("Bearer abc.DEF-123")).toBe("abc.DEF-123");
  });
  it.each([null, "", "Bearer ", "Basic abc", "bearer abc", "Bearer a b", "Bearer é", `Bearer ${"a".repeat(600)}`])(
    "rejects %j",
    (h) => {
      expect(bearerToken(h)).toBeNull();
    },
  );
});

describe("constantTimeEqual", () => {
  it("compares contents and lengths", () => {
    expect(constantTimeEqual(new Uint8Array([1, 2]), new Uint8Array([1, 2]))).toBe(true);
    expect(constantTimeEqual(new Uint8Array([1, 2]), new Uint8Array([1, 3]))).toBe(false);
    expect(constantTimeEqual(new Uint8Array([1, 2]), new Uint8Array([1, 2, 0]))).toBe(false);
  });
});

describe("authorize", () => {
  it("returns the token digest for the right secret", async () => {
    const key = await authorize("Bearer s3cret", "s3cret");
    expect(key).toBe(hex(await sha256("s3cret")));
    expect(key).toHaveLength(64);
  });
  it("rejects wrong, missing or empty secrets", async () => {
    expect(await authorize("Bearer nope", "s3cret")).toBeNull();
    expect(await authorize(null, "s3cret")).toBeNull();
    expect(await authorize("Bearer s3cret", undefined)).toBeNull();
    expect(await authorize(null, "")).toBeNull();
    expect(await authorize(null, undefined)).toBeNull();
  });
});
