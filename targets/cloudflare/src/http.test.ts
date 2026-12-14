import { describe, expect, it } from "vitest";
import { classifyDbError, errorBody } from "./errors";
import { errorResponse, isJsonContentType, notFound } from "./http";

describe("classifyDbError", () => {
  it("maps unique violations and hides everything else", () => {
    expect(classifyDbError(new Error("D1_ERROR: UNIQUE constraint failed: anomaly_t0.id: SQLITE_CONSTRAINT"))).toBe("unique-violation");
    expect(classifyDbError(new Error("no such table"))).toBe("internal");
    expect(classifyDbError("UNIQUE constraint failed")).toBe("unique-violation");
  });
});

describe("responses", () => {
  it("uses the contract statuses and short codes", async () => {
    const r = errorResponse("rate-limited");
    expect(r.status).toBe(429);
    expect(await r.json()).toEqual({ status: "fail", txn: [], error: "rate-limited", bookmark: null });
    expect(errorResponse("unauthorized").status).toBe(401);
    expect(errorResponse("too-large").status).toBe(413);
    expect(errorResponse("bad-request").status).toBe(400);
    expect(errorResponse("unique-violation").status).toBe(200);
    expect(errorBody("no-sentinel")).toEqual({ status: "fail", txn: [], error: "no-sentinel", bookmark: null });
    expect(errorResponse("no-sentinel").status).toBe(200);
    expect(errorBody("internal").status).toBe("info");
  });
  it("sets no CORS headers", () => {
    const r = errorResponse("internal");
    expect(r.status).toBe(500);
    expect([...r.headers.keys()].some((k) => k.startsWith("access-control"))).toBe(false);
  });
  it("returns 404 with an empty body", async () => {
    const r = notFound();
    expect(r.status).toBe(404);
    expect(await r.text()).toBe("");
  });
  it("recognises JSON content types", () => {
    expect(isJsonContentType("application/json")).toBe(true);
    expect(isJsonContentType("Application/JSON; charset=utf-8")).toBe(true);
    expect(isJsonContentType("text/plain")).toBe(false);
    expect(isJsonContentType(null)).toBe(false);
  });
});
