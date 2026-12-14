/// <reference lib="webworker" />
/**
 * The checker worker: loads the WASM build of `anomaly-core` and answers
 * check requests. The page cancels a check by terminating this worker and
 * starting a new one.
 */
import { handleCheck } from "./engine";
import { loadWasm } from "./wasm";
import type { FromWorker, ToWorker } from "./protocol";

declare const self: DedicatedWorkerGlobalScope;

const post = (msg: FromWorker): void => {
  self.postMessage(msg);
};

const ready = loadWasm();

void ready.then((loaded) => {
  post(loaded.ok ? { type: "ready" } : { type: "wasm-unavailable", message: loaded.message });
});

self.onmessage = (event: MessageEvent<ToWorker>): void => {
  const req = event.data;
  void ready.then(async (loaded) => {
    if (!loaded.ok) {
      post({ type: "error", id: req.id, error: { kind: "unavailable", line: 0, message: loaded.message } });
      return;
    }
    await handleCheck(req, loaded.check, post);
  });
};
