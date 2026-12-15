import { describe, expect, it, vi } from "vitest";
import { CheckClient, type ClientEvent, sharedChecker, startCheckerWhenIdle, type WorkerLike } from "./client";
import type { FromWorker, ToWorker } from "./protocol";
import { compileModule, type CompileEnv, loadWasm, type WasmLoaders } from "./wasm";

class FakeWorker implements WorkerLike {
  sent: ToWorker[] = [];
  terminated = false;
  onmessage: ((event: MessageEvent<FromWorker>) => void) | null = null;
  onerror: ((event: ErrorEvent) => void) | null = null;
  postMessage(msg: ToWorker): void {
    this.sent.push(msg);
  }
  terminate(): void {
    this.terminated = true;
  }
  emit(msg: FromWorker): void {
    this.onmessage?.(new MessageEvent("message", { data: msg }));
  }
}

const MODULE = { compiled: "module" } as unknown as WebAssembly.Module;
const STARTUP = { compileMs: 40, instantiateMs: 4, totalMs: 44, compiled: true };

function setup() {
  const workers: FakeWorker[] = [];
  const events: ClientEvent[] = [];
  let t = 0;
  const client = new CheckClient(
    () => {
      const w = new FakeWorker();
      workers.push(w);
      return w;
    },
    () => (t += 10),
  );
  client.subscribe((e) => events.push(e));
  return { client, workers, events };
}

const opts = { maxBytes: 10, stepBudget: null };

describe("check client", () => {
  it("starts the worker, posts requests and forwards messages for the current one", () => {
    const { client, workers, events } = setup();
    expect(workers[0]?.sent).toEqual([{ type: "start", module: null }]);
    const id = client.check("text", opts);
    expect(workers[0]?.sent[1]).toEqual({ type: "check", id, source: "text", options: opts });
    expect(client.busy).toBe(true);
    workers[0]?.emit({ type: "ready", startup: STARTUP, module: MODULE });
    workers[0]?.emit({ type: "progress", id: id + 100, stage: "reading", loaded: 1, total: 2 });
    workers[0]?.emit({ type: "progress", id, stage: "reading", loaded: 1, total: 2 });
    workers[0]?.emit({ type: "error", id, error: { kind: "malformed", line: 1, message: "m" } });
    expect(events.map((e) => e.type)).toEqual(["ready", "progress", "error"]);
    expect(events[0]).toEqual({ type: "ready", startup: STARTUP, spawnMs: 10 });
    expect(client.busy).toBe(false);
  });

  it("replays the ready state to late subscribers and stops after unsubscribe", () => {
    const { client, workers } = setup();
    workers[0]?.emit({ type: "ready", startup: STARTUP, module: MODULE });
    const late: ClientEvent[] = [];
    const off = client.subscribe((e) => late.push(e));
    expect(late.map((e) => e.type)).toEqual(["ready"]);
    off();
    workers[0]?.emit({ type: "wasm-unavailable", message: "x" });
    expect(late).toHaveLength(1);
  });

  it("cancels by terminating and respawning the worker with the compiled module", () => {
    const { client, workers, events } = setup();
    workers[0]?.emit({ type: "ready", startup: STARTUP, module: MODULE });
    const id = client.check("text", opts);
    client.cancel();
    expect(workers[0]?.terminated).toBe(true);
    expect(workers).toHaveLength(2);
    expect(workers[1]?.sent).toEqual([{ type: "start", module: MODULE }]);
    workers[0]?.emit({ type: "result", id, result: { report: {} as never, timing: { checkMs: 1, checkNumber: 1 }, tables: [], ops: [] } });
    expect(events.map((e) => e.type)).toEqual(["ready"]);
    client.dispose();
    expect(workers[1]?.terminated).toBe(true);
  });

  it("reports worker crashes and factory failures", () => {
    const { workers, events } = setup();
    const ev = new ErrorEvent("error", { message: "" });
    const prevent = vi.spyOn(ev, "preventDefault");
    workers[0]?.onerror?.(ev);
    expect(prevent).toHaveBeenCalled();
    expect(events).toEqual([{ type: "crashed", message: "the checker worker stopped" }]);
    const failed: ClientEvent[] = [];
    new CheckClient(() => {
      throw new Error("no workers");
    }).subscribe((e) => failed.push(e));
    expect(failed).toEqual([{ type: "wasm-unavailable", message: "no workers" }]);
  });

  it("starts the shared checker at idle time, or after a timeout without idle callbacks", () => {
    const idle = vi.fn((cb: () => void) => {
      cb();
      return 1;
    });
    const start = vi.fn();
    startCheckerWhenIdle({ requestIdleCallback: idle, setTimeout: () => 0 }, start);
    expect(idle).toHaveBeenCalledWith(expect.any(Function), { timeout: 2000 });
    expect(start).toHaveBeenCalledTimes(1);
    const later = vi.fn((cb: () => void) => {
      cb();
    });
    startCheckerWhenIdle({ setTimeout: later }, start);
    expect(later).toHaveBeenCalledWith(expect.any(Function), 200);
    expect(start).toHaveBeenCalledTimes(2);
  });

  it("creates one shared checker", () => {
    const created: unknown[] = [];
    vi.stubGlobal(
      "Worker",
      class {
        onmessage = null;
        onerror = null;
        constructor() {
          created.push(this);
        }
        postMessage(): void {}
        terminate(): void {}
      },
    );
    expect(sharedChecker()).toBe(sharedChecker());
    expect(created).toHaveLength(1);
    vi.unstubAllGlobals();
  });
});

function env(over: Partial<CompileEnv> = {}): CompileEnv {
  let t = 0;
  return {
    fetch: () => Promise.resolve(new Response("bytes", { headers: { "Content-Type": "application/wasm" } })),
    compileStreaming: () => Promise.resolve(MODULE),
    compile: () => Promise.resolve(MODULE),
    now: () => (t += 5),
    ...over,
  };
}

const loaders = (glue: unknown): WasmLoaders => ({
  glue: { a: () => Promise.resolve(glue) },
  binary: { b: () => Promise.resolve("/m.wasm") },
});

describe("WASM loading", () => {
  it("reports a build without the module", async () => {
    expect(await loadWasm({ glue: {}, binary: {} })).toEqual({ ok: false, message: "This build does not include the WebAssembly checker." });
  });

  it("compiles, instantiates and times the module", async () => {
    const init = vi.fn(() => Promise.resolve());
    const check = (): string => "{}";
    const r = await loadWasm(loaders({ default: init, check }), null, env());
    expect(init).toHaveBeenCalledWith({ module_or_path: MODULE });
    expect(r).toEqual({ ok: true, check, module: MODULE, timing: { compileMs: 5, instantiateMs: 5, totalMs: 10, compiled: true } });
  });

  it("reuses a compiled module without fetching", async () => {
    const fetch = vi.fn();
    const init = vi.fn(() => Promise.resolve());
    const r = await loadWasm(loaders({ default: init, check: () => "" }), MODULE, env({ fetch }));
    expect(fetch).not.toHaveBeenCalled();
    expect(r).toMatchObject({ ok: true, timing: { compileMs: 0, compiled: false } });
  });

  it("reports bad shapes, a missing URL and failed instantiation", async () => {
    expect(await loadWasm(loaders({ check: 1 }), null, env())).toMatchObject({ ok: false, message: expect.stringContaining("shape") as string });
    const noUrl = { glue: loaders({ default: () => Promise.resolve(), check: () => "" }).glue, binary: { b: () => Promise.resolve(3) } };
    expect(await loadWasm(noUrl, null, env())).toMatchObject({ ok: false, message: expect.stringContaining("no URL") as string });
    const failing = { default: () => Promise.reject(new Error("CompileError")), check: () => "" };
    expect(await loadWasm(loaders(failing), null, env())).toMatchObject({ ok: false, message: expect.stringContaining("CompileError") as string });
    // A loader may reject with a non-Error value; that path is what is tested.
    // eslint-disable-next-line @typescript-eslint/prefer-promise-reject-errors
    const rejecting: WasmLoaders = { glue: { a: () => Promise.reject("x") }, binary: { b: () => Promise.resolve("/m.wasm") } };
    expect(await loadWasm(rejecting, null, env())).toMatchObject({ ok: false, message: expect.stringContaining("x") as string });
  });
});

describe("streaming compile", () => {
  const bad = (): Promise<WebAssembly.Module> => Promise.reject(new TypeError("Incorrect response MIME type"));

  it("falls back to compiling the bytes when the server sends another type", async () => {
    const compile = vi.fn(() => Promise.resolve(MODULE));
    const plain = env({
      fetch: () => Promise.resolve(new Response("bytes", { headers: { "Content-Type": "application/octet-stream" } })),
      compileStreaming: bad,
      compile,
    });
    expect(await compileModule("/m.wasm", plain)).toBe(MODULE);
    expect(compile).toHaveBeenCalled();
  });

  it("rethrows real compile errors and reports failed fetches", async () => {
    await expect(compileModule("/m.wasm", env({ compileStreaming: bad }))).rejects.toThrow("MIME");
    const missing = env({ fetch: () => Promise.resolve(new Response("", { status: 404 })), compileStreaming: bad });
    await expect(compileModule("/m.wasm", missing)).rejects.toThrow("status 404");
  });
});
