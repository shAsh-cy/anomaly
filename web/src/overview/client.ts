/**
 * Page-side handle on the timeline worker. Grid and window requests are
 * coalesced: while one is in flight, only the latest new request waits,
 * and the ones it replaced resolve to null. This keeps brushing at the
 * pace of the worker instead of queueing a request per pointer event.
 */
import type { Grid, GridRequest } from "./aggregate";
import type { FromTimeline, HistoryMeta, LoadFailure, ToTimeline, WindowReply, WindowRequest } from "./protocol";

export interface TimelineWorkerLike {
  postMessage(msg: ToTimeline): void;
  terminate(): void;
  onmessage: ((event: MessageEvent<FromTimeline>) => void) | null;
  onerror: ((event: ErrorEvent) => void) | null;
}

export type TimelineWorkerFactory = () => TimelineWorkerLike;

export type LoadOutcome = { ok: true; load: number; meta: HistoryMeta } | { ok: false; reason: LoadFailure | "no-worker" };

export function defaultTimelineWorker(): TimelineWorkerLike {
  return new Worker(new URL("./worker.ts", import.meta.url), { type: "module", name: "anomaly-timeline" });
}

type Resolve = (msg: FromTimeline | null) => void;

/** One request in flight per kind; the newest waiting request replaces older ones. */
class Lane<Req> {
  private busy = false;
  private waiting: { req: Req; resolve: Resolve } | null = null;

  constructor(private readonly send: (req: Req, resolve: Resolve) => void) {}

  request(req: Req): Promise<FromTimeline | null> {
    return new Promise((resolve) => {
      if (!this.busy) {
        this.busy = true;
        this.send(req, (m) => {
          this.done(m, resolve);
        });
        return;
      }
      this.waiting?.resolve(null);
      this.waiting = { req, resolve };
    });
  }

  private done(msg: FromTimeline | null, resolve: Resolve): void {
    resolve(msg);
    const next = this.waiting;
    this.waiting = null;
    if (next === null) {
      this.busy = false;
      return;
    }
    this.send(next.req, (m) => {
      this.done(m, next.resolve);
    });
  }
}

export class TimelineClient {
  private worker: TimelineWorkerLike | null = null;
  private nextId = 1;
  private readonly pending = new Map<number, Resolve>();
  private last: { source: Blob | string; outcome: Promise<LoadOutcome> } | null = null;
  private readonly grids: Lane<{ load: number; req: GridRequest }>;
  private readonly windows: Lane<{ load: number; req: WindowRequest }>;

  constructor(factory: TimelineWorkerFactory = defaultTimelineWorker) {
    try {
      this.worker = factory();
      this.worker.onmessage = (event) => {
        const msg = event.data;
        const resolve = this.pending.get(msg.id);
        this.pending.delete(msg.id);
        resolve?.(msg);
      };
      this.worker.onerror = (event) => {
        event.preventDefault();
        this.fail();
      };
    } catch {
      this.worker = null;
    }
    this.grids = new Lane((r, resolve) => {
      this.send({ type: "grid", id: this.nextId, load: r.load, req: r.req }, resolve);
    });
    this.windows = new Lane((r, resolve) => {
      this.send({ type: "window", id: this.nextId, load: r.load, req: r.req }, resolve);
    });
  }

  private send(msg: ToTimeline, resolve: Resolve): void {
    if (this.worker === null) {
      resolve(null);
      return;
    }
    this.nextId = msg.id + 1;
    this.pending.set(msg.id, resolve);
    this.worker.postMessage(msg);
  }

  private fail(): void {
    for (const resolve of this.pending.values()) resolve(null);
    this.pending.clear();
    this.worker?.terminate();
    this.worker = null;
    this.last = null;
  }

  /** Index a history; the same source object loads once. */
  load(source: Blob | string): Promise<LoadOutcome> {
    if (this.last?.source === source) return this.last.outcome;
    const id = this.nextId;
    const outcome = new Promise<LoadOutcome>((resolve) => {
      this.send({ type: "load", id, source }, (m) => {
        if (m?.type === "loaded") resolve({ ok: true, load: id, meta: m.meta });
        else resolve({ ok: false, reason: m?.type === "load-failed" ? m.reason : "no-worker" });
      });
    });
    this.last = { source, outcome };
    return outcome;
  }

  async grid(load: number, req: GridRequest): Promise<{ grid: Grid; ms: number } | null> {
    const m = await this.grids.request({ load, req });
    return m?.type === "grid" ? { grid: m.grid, ms: m.ms } : null;
  }

  async window(load: number, req: WindowRequest): Promise<WindowReply | null> {
    const m = await this.windows.request({ load, req });
    return m?.type === "window" ? m.window : null;
  }

  dispose(): void {
    this.fail();
  }
}

let shared: TimelineClient | null = null;

/** The app's timeline worker, created on first use. */
export function sharedTimeline(): TimelineClient {
  shared ??= new TimelineClient();
  return shared;
}
