/**
 * A timeline "worker" that runs the engine in the same thread, for tests
 * and for environments without workers. Messages are delivered
 * asynchronously, as from a real worker.
 */
import type { TimelineWorkerLike } from "./client";
import { TimelineEngine } from "./engine";
import type { FromTimeline, ToTimeline } from "./protocol";

export class InProcessTimeline implements TimelineWorkerLike {
  onmessage: ((event: MessageEvent<FromTimeline>) => void) | null = null;
  onerror: ((event: ErrorEvent) => void) | null = null;
  terminated = false;
  private queue: Promise<void> = Promise.resolve();
  private readonly engine = new TimelineEngine((msg) => {
    if (!this.terminated) this.onmessage?.(new MessageEvent("message", { data: msg }));
  });

  postMessage(msg: ToTimeline): void {
    this.queue = this.queue.then(() => this.engine.handle(msg));
  }

  terminate(): void {
    this.terminated = true;
  }
}
