/// <reference lib="webworker" />
/** The timeline worker: indexes a history and answers drawing requests. */
import { TimelineEngine } from "./engine";
import type { ToTimeline } from "./protocol";

declare const self: DedicatedWorkerGlobalScope;

const engine = new TimelineEngine((msg, transfer) => {
  self.postMessage(msg, transfer);
});

// Requests are handled one at a time, in order.
let queue: Promise<void> = Promise.resolve();
self.onmessage = (event: MessageEvent<ToTimeline>): void => {
  queue = queue.then(() => engine.handle(event.data));
};
