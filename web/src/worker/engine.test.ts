// @vitest-environment node
import { describe, expect, it } from "vitest";
import { CheckTimer, handleCheck, optionsJson } from "./engine";
import { type CheckRequest, type CheckRequestOptions, type FromWorker, wasmError } from "./protocol";
import { readChunked } from "./read";
import { SCENARIOS } from "../test/fixtures";

const opts: CheckRequestOptions = { maxBytes: 100_000, stepBudget: null };
const req = (source: Blob | string, options = opts): CheckRequest => ({ type: "check", id: 7, source, options });

async function run(r: CheckRequest, check: (i: string, o: string) => string): Promise<FromWorker[]> {
  const out: FromWorker[] = [];
  await handleCheck(r, check, (m) => out.push(m));
  return out;
}

const history = SCENARIOS.miss.history;
const reportJson = JSON.stringify(SCENARIOS.miss.report);

describe("worker engine", () => {
  it("reads a blob in chunks, checks it and attaches referenced ops", async () => {
    let seenOpts = "";
    const out = await run(req(new Blob([history]), { maxBytes: 1_000_000, stepBudget: 5 }), (_i, o) => {
      seenOpts = o;
      return reportJson;
    });
    expect(JSON.parse(seenOpts)).toEqual({ max_bytes: 1_000_000, step_budget: 5 });
    expect(out[0]).toMatchObject({ type: "progress", stage: "reading", loaded: 0 });
    expect(out.at(-2)).toMatchObject({ type: "progress", stage: "checking" });
    const last = out.at(-1);
    expect(last?.type).toBe("result");
    if (last?.type !== "result") throw new Error("no result");
    expect(last.result.tables).toEqual(["t0"]);
    expect(last.result.ops.map((o) => o.index).sort()).toEqual([4, 5, 6, 7]);
    expect(last.result.timing.checkNumber).toBe(1);
  });

  it("times each check and counts checks per module instance", async () => {
    let t = 0;
    const timer = new CheckTimer(() => (t += 7));
    const posts: FromWorker[] = [];
    for (let i = 0; i < 2; i++) await handleCheck(req(history), () => reportJson, (m) => posts.push(m), timer);
    const results = posts.flatMap((m) => (m.type === "result" ? [m.result.timing] : []));
    expect(results).toEqual([
      { checkMs: 7, checkNumber: 1 },
      { checkMs: 7, checkNumber: 2 },
    ]);
  });

  it("refuses inputs over the cap before checking", async () => {
    const out = await run(req("x".repeat(200_000)), () => {
      throw new Error("must not run");
    });
    expect(out).toEqual([{ type: "error", id: 7, error: expect.objectContaining({ kind: "too-large" }) as unknown }]);
  });

  it("passes WASM errors through with their line", async () => {
    const out = await run(req(history), () => '{"error":{"kind":"malformed","line":3,"message":"bad"}}');
    expect(out.at(-1)).toEqual({ type: "error", id: 7, error: { kind: "malformed", line: 3, message: "bad" } });
  });

  it("reports crashes, invalid JSON and invalid reports as internal errors", async () => {
    const thrown = await run(req(history), () => {
      throw new Error("unreachable executed");
    });
    expect(thrown.at(-1)).toMatchObject({ error: { kind: "internal", message: "unreachable executed" } });
    const notJson = await run(req(history), () => "{");
    expect(notJson.at(-1)).toMatchObject({ error: { kind: "internal" } });
    const badReport = await run(req(history), () => '{"v":1}');
    expect(badReport.at(-1)).toMatchObject({ error: { kind: "internal" } });
    const nonError = await run(req(history), () => {
      // WASM traps can surface as non-Error values; that path is what is tested.
      // eslint-disable-next-line @typescript-eslint/only-throw-error
      throw "string";
    });
    expect(nonError.at(-1)).toMatchObject({ error: { message: "the checker stopped unexpectedly" } });
  });

  it("reports unreadable files", async () => {
    const broken = { size: 10, slice: () => ({ arrayBuffer: () => Promise.reject(new Error("io")) }) };
    const out = await run(req(broken as unknown as Blob), () => reportJson);
    expect(out.at(-1)).toMatchObject({ error: { kind: "malformed", message: "the file could not be read" } });
  });

  it("encodes options", () => {
    expect(optionsJson({ maxBytes: 5, stepBudget: null })).toBe('{"max_bytes":5}');
  });
});

describe("protocol", () => {
  it("parses error objects and ignores reports", () => {
    expect(wasmError({ v: 1 })).toBeNull();
    expect(wasmError(null)).toBeNull();
    expect(wasmError({ error: { kind: "limit", line: 2, message: "m" } })).toEqual({ kind: "limit", line: 2, message: "m" });
    expect(wasmError({ error: { kind: "weird" } })).toMatchObject({ kind: "internal" });
  });
});

describe("chunked reading", () => {
  it("decodes multi-byte characters split across chunks", async () => {
    const text = "abé中😀z".repeat(5);
    const progress: number[] = [];
    const out = await readChunked(new Blob([text]), (l) => progress.push(l), 3);
    expect(out).toBe(text);
    expect(progress[0]).toBe(0);
    expect(progress.at(-1)).toBe(new TextEncoder().encode(text).length);
  });

  it("reads an empty blob", async () => {
    expect(await readChunked(new Blob([]), () => undefined)).toBe("");
  });
});
