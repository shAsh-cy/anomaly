/**
 * Page-side handle on the checker worker. Cancel terminates the worker and
 * starts a fresh one, which is the only way to stop a synchronous WASM call.
 */
import type { CheckRequestOptions, FromWorker, ToWorker } from "./protocol";

export interface WorkerLike {
  postMessage(msg: ToWorker): void;
  terminate(): void;
  onmessage: ((event: MessageEvent<FromWorker>) => void) | null;
  onerror: ((event: ErrorEvent) => void) | null;
}

export type WorkerFactory = () => WorkerLike;

export type ClientEvent = FromWorker | { type: "crashed"; message: string };

export function defaultWorkerFactory(): WorkerLike {
  return new Worker(new URL("./worker.ts", import.meta.url), { type: "module", name: "anomaly-checker" });
}

export class CheckClient {
  private worker: WorkerLike | null = null;
  private nextId = 1;
  private current: number | null = null;
  private readonly factory: WorkerFactory;
  private readonly listener: (event: ClientEvent) => void;

  constructor(listener: (event: ClientEvent) => void, factory: WorkerFactory = defaultWorkerFactory) {
    this.listener = listener;
    this.factory = factory;
    this.spawn();
  }

  private spawn(): void {
    let worker: WorkerLike;
    try {
      worker = this.factory();
    } catch (e) {
      this.listener({ type: "wasm-unavailable", message: e instanceof Error ? e.message : "worker failed" });
      return;
    }
    worker.onmessage = (event) => {
      const msg = event.data;
      // Drop messages for requests that were superseded or cancelled.
      if ("id" in msg && msg.id !== this.current) return;
      if (msg.type === "result" || msg.type === "error") this.current = null;
      this.listener(msg);
    };
    worker.onerror = (event) => {
      event.preventDefault();
      this.current = null;
      this.listener({ type: "crashed", message: event.message || "the checker worker stopped" });
    };
    this.worker = worker;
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
  }
}
