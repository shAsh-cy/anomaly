/**
 * Page-side handle on the checker worker. One client is shared by the app
 * and started when the browser is idle after the first render, so the
 * WASM module is compiled once per page load. Cancel terminates the worker,
 * the only way to stop a synchronous WASM call, and starts a new one with
 * the module already compiled.
 */
import type { CheckRequestOptions, FromWorker, StartupTiming, ToWorker } from "./protocol";

export interface WorkerLike {
  postMessage(msg: ToWorker): void;
  terminate(): void;
  onmessage: ((event: MessageEvent<FromWorker>) => void) | null;
  onerror: ((event: ErrorEvent) => void) | null;
}

export type WorkerFactory = () => WorkerLike;

/** Ready events carry the start-up timing; the compiled module stays in the client. */
export type ClientEvent =
  | Exclude<FromWorker, { type: "ready" }>
  | { type: "ready"; startup: StartupTiming; spawnMs: number }
  | { type: "crashed"; message: string };

export type Listener = (event: ClientEvent) => void;

export function defaultWorkerFactory(): WorkerLike {
  return new Worker(new URL("./worker.ts", import.meta.url), { type: "module", name: "anomaly-checker" });
}

export class CheckClient {
  private worker: WorkerLike | null = null;
  private nextId = 1;
  private current: number | null = null;
  private module: WebAssembly.Module | null = null;
  private readonly listeners = new Set<Listener>();
  /** The last ready or unavailable event, replayed to late subscribers. */
  private status: ClientEvent | null = null;
  private readonly factory: WorkerFactory;
  private readonly now: () => number;

  constructor(factory: WorkerFactory = defaultWorkerFactory, now: () => number = () => performance.now()) {
    this.factory = factory;
    this.now = now;
    this.spawn();
  }

  /** Listen to worker events; returns the unsubscribe function. */
  subscribe(listener: Listener): () => void {
    this.listeners.add(listener);
    if (this.status !== null) listener(this.status);
    return () => {
      this.listeners.delete(listener);
    };
  }

  private emit(event: ClientEvent): void {
    for (const l of this.listeners) l(event);
  }

  private spawn(): void {
    const spawnedAt = this.now();
    this.status = null;
    let worker: WorkerLike;
    try {
      worker = this.factory();
    } catch (e) {
      this.status = { type: "wasm-unavailable", message: e instanceof Error ? e.message : "worker failed" };
      this.emit(this.status);
      return;
    }
    worker.onmessage = (event) => {
      const msg = event.data;
      if (msg.type === "ready") {
        this.module = msg.module;
        this.status = { type: "ready", startup: msg.startup, spawnMs: this.now() - spawnedAt };
        this.emit(this.status);
        return;
      }
      if (msg.type === "wasm-unavailable") this.status = msg;
      // Drop messages for requests that were superseded or cancelled.
      if ("id" in msg && msg.id !== this.current) return;
      if (msg.type === "result" || msg.type === "error") this.current = null;
      this.emit(msg);
    };
    worker.onerror = (event) => {
      event.preventDefault();
      this.current = null;
      this.emit({ type: "crashed", message: event.message || "the checker worker stopped" });
    };
    this.worker = worker;
    worker.postMessage({ type: "start", module: this.module });
  }

  /** Start a check; returns its id. */
  check(source: Blob | string, options: CheckRequestOptions): number {
    const id = this.nextId++;
    this.current = id;
    this.worker?.postMessage({ type: "check", id, source, options });
    return id;
  }

  get busy(): boolean {
    return this.current !== null;
  }

  /** Stop the running check by replacing the worker. */
  cancel(): void {
    this.current = null;
    this.worker?.terminate();
    this.worker = null;
    this.spawn();
  }

  dispose(): void {
    this.current = null;
    this.worker?.terminate();
    this.worker = null;
    this.listeners.clear();
  }
}

let shared: CheckClient | null = null;

/** The app's checker, created on first use. */
export function sharedChecker(): CheckClient {
  shared ??= new CheckClient();
  return shared;
}

interface IdleHost {
  requestIdleCallback?: (cb: () => void, opts?: { timeout: number }) => number;
  setTimeout: (cb: () => void, ms: number) => unknown;
}

/** Start the shared checker when the browser is idle (at most 2 s after the call). */
export function startCheckerWhenIdle(host: IdleHost = globalThis, start: () => unknown = sharedChecker): void {
  const run = (): void => {
    start();
  };
  if (typeof host.requestIdleCallback === "function") host.requestIdleCallback(run, { timeout: 2000 });
  else host.setTimeout(run, 200);
}
