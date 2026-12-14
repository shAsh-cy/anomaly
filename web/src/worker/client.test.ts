import { describe, expect, it, vi } from "vitest";
import { CheckClient, type ClientEvent, type WorkerLike } from "./client";
import type { FromWorker, ToWorker } from "./protocol";
import { loadWasm } from "./wasm";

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

function setup() {
  const workers: FakeWorker[] = [];
  const events: ClientEvent[] = [];
  const client = new CheckClient(
    (e) => events.push(e),
    () => {
      const w = new FakeWorker();
      workers.push(w);
      return w;
    },
  );
  return { client, workers, events };
}

const opts = { maxBytes: 10, stepBudget: null };

describe("check client", () => {
  it("posts requests and forwards messages for the current one", () => {
    const { client, workers, events } = setup();
    const id = client.check("text", opts);
    expect(workers[0]?.sent).toEqual([{ type: "check", id, source: "text", options: opts }]);
    expect(client.busy).toBe(true);
    workers[0]?.emit({ type: "ready" });
    workers[0]?.emit({ type: "progress", id: id + 100, stage: "reading", loaded: 1, total: 2 });
    workers[0]?.emit({ type: "progress", id, stage: "reading", loaded: 1, total: 2 });
    workers[0]?.emit({ type: "error", id, error: { kind: "malformed", line: 1, message: "m" } });
    expect(events.map((e) => e.type)).toEqual(["ready", "progress", "error"]);
    expect(client.busy).toBe(false);
  });

  it("cancels by terminating and respawning the worker", () => {
    const { client, workers, events } = setup();
    const id = client.check("text", opts);
    client.cancel();
    expect(workers[0]?.terminated).toBe(true);
    expect(workers).toHaveLength(2);
    workers[0]?.emit({ type: "result", id, result: { report: {} as never, tables: [], ops: [] } });
    expect(events).toEqual([]);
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
    new CheckClient(
      (e) => failed.push(e),
      () => {
        throw new Error("no workers");
      },
    );
    expect(failed).toEqual([{ type: "wasm-unavailable", message: "no workers" }]);
  });
});

describe("WASM loading", () => {
  it("reports a build without the module", async () => {
    expect(await loadWasm({})).toEqual({ ok: false, message: "This build does not include the WebAssembly checker." });
  });

  it("initialises the module and exposes check", async () => {
    const init = vi.fn(() => Promise.resolve());
    const check = (): string => "{}";
    const r = await loadWasm({ a: () => Promise.resolve({ default: init, check }) });
    expect(init).toHaveBeenCalled();
    expect(r).toEqual({ ok: true, check });
  });

  it("reports bad shapes and failed instantiation", async () => {
    expect(await loadWasm({ a: () => Promise.resolve({ check: 1 }) })).toMatchObject({ ok: false, message: expect.stringContaining("shape") as string });
    const failing = { default: () => Promise.reject(new Error("CompileError")), check: () => "" };
    expect(await loadWasm({ a: () => Promise.resolve(failing) })).toMatchObject({ ok: false, message: expect.stringContaining("CompileError") as string });
    // A loader may reject with a non-Error value; that path is what is tested.
    // eslint-disable-next-line @typescript-eslint/prefer-promise-reject-errors
    expect(await loadWasm({ a: () => Promise.reject("x") })).toMatchObject({ ok: false, message: expect.stringContaining("x") as string });
  });
});
