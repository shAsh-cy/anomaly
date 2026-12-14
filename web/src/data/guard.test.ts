import { describe, expect, it } from "vitest";
import { arr, bool, dict, int, literal, nonNegInt, nullable, num, obj, optional, record, str, tagged, tuple2, validate, ValidationError } from "./guard";

describe("guards", () => {
  it("accepts matching primitives", () => {
    expect(num(1.5, "$")).toBe(1.5);
    expect(int(2, "$")).toBe(2);
    expect(nonNegInt(0, "$")).toBe(0);
    expect(str("a", "$")).toBe("a");
    expect(bool(false, "$")).toBe(false);
    expect(literal("a", "b")("b", "$")).toBe("b");
    expect(nullable(int)(null, "$")).toBeNull();
    expect(optional(int)(undefined, "$")).toBeUndefined();
  });

  it("rejects mismatches with a path", () => {
    expect(() => num("1", "$.x")).toThrow("$.x: expected a number, got a string");
    expect(() => num(Number.NaN, "$")).toThrow(ValidationError);
    expect(() => int(1.5, "$")).toThrow("integer");
    expect(() => nonNegInt(-1, "$")).toThrow("non-negative");
    expect(() => str(null, "$")).toThrow("got null");
    expect(() => bool([], "$")).toThrow("got an array");
    expect(() => literal("a")("c", "$")).toThrow("one of a");
    expect(() => record([], "$")).toThrow("expected an object");
    expect(() => arr(int)({}, "$")).toThrow("expected an array, got an object");
    expect(() => tuple2(int, int)([1], "$")).toThrow("pair");
  });

  it("checks nested shapes and reports the failing path", () => {
    const check = obj({ a: arr(obj({ b: int })), c: optional(str) });
    expect(check({ a: [{ b: 1 }], extra: true }, "$")).toEqual({ a: [{ b: 1 }] });
    const r = validate(check, { a: [{ b: 1 }, { b: "x" }] });
    expect(r).toEqual({ ok: false, error: "$.a[1].b: expected a number, got a string" });
    expect(dict(int)({ x: 1 }, "$")).toEqual({ x: 1 });
    expect(() => dict(int)({ x: "1" }, "$")).toThrow("$.x");
    expect(tuple2(int, str)([1, "a"], "$")).toEqual([1, "a"]);
  });

  it("dispatches tagged unions", () => {
    const check = tagged<{ k: "a"; n: number } | { k: "b" }>("k", {
      a: obj({ k: literal("a"), n: int }),
      b: obj({ k: literal("b") }),
    });
    expect(check({ k: "a", n: 1 }, "$")).toEqual({ k: "a", n: 1 });
    expect(() => check({ k: "z" }, "$")).toThrow('unknown variant "z"');
    expect(() => check({ k: 1 }, "$")).toThrow("string tag");
  });

  it("rethrows errors that are not validation errors", () => {
    const boom = (): never => {
      throw new TypeError("boom");
    };
    expect(() => validate(boom, 1)).toThrow(TypeError);
  });
});
