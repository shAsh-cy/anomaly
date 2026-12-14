import { describe, expect, it } from "vitest";
import { dataUrl, loadData } from "./load";
import { matrixCheck } from "./schemas";
import { fixtureFetch } from "../test/fixtures";

describe("loadData", () => {
  it("resolves paths against the base URL", () => {
    expect(dataUrl("a.json", "/")).toBe("/data/a.json");
    expect(dataUrl("a.json", "/app")).toBe("/app/data/a.json");
  });

  it("loads and validates a file", async () => {
    const r = await loadData("matrix.json", matrixCheck, fixtureFetch());
    expect(r.status).toBe("ok");
  });

  it("treats 404, network errors and HTML fallbacks as missing", async () => {
    expect(await loadData("nope.json", matrixCheck, fixtureFetch())).toEqual({ status: "missing" });
    expect(await loadData("x.json", matrixCheck, () => Promise.reject(new Error("offline")))).toEqual({ status: "missing" });
    const html = () => Promise.resolve(new Response("<!doctype html>", { headers: { "content-type": "text/html" } }));
    expect(await loadData("x.json", matrixCheck, html)).toEqual({ status: "missing" });
  });

  it("reports invalid JSON, shapes and HTTP errors", async () => {
    const bad = await loadData("matrix.json", matrixCheck, fixtureFetch({ "matrix.json": "{nope" }));
    expect(bad).toEqual({ status: "invalid", error: "matrix.json is not valid JSON" });
    const shape = await loadData("matrix.json", matrixCheck, fixtureFetch({ "matrix.json": { v: 1 } }));
    expect(shape).toMatchObject({ status: "invalid" });
    const err = await loadData("m.json", matrixCheck, () => Promise.resolve(new Response("", { status: 500 })));
    expect(err).toEqual({ status: "invalid", error: "HTTP 500" });
  });
});
