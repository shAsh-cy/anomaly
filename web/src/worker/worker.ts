/// <reference lib="webworker" />
/**
 * The checker worker: on its "start" message it compiles (or reuses) the
 * WASM build of `anomaly-core`, then answers check requests with one
 * module instance. The page cancels a check by terminating this worker and
 * starting a new one with the compiled module.
 */
import { CheckTimer, handleCheck } from "./engine";
import { loadWasm, type WasmLoad } from "./wasm";
import type { FromWorker, ToWorker } from "./protocol";

declare const self: DedicatedWorkerGlobalScope;

const post = (msg: FromWorker): void => {
  self.postMessage(msg);
};

let ready: Promise<WasmLoad> | null = null;
const timer = new CheckTimer();

self.onmessage = (event: MessageEvent<ToWorker>): void => {
  const req = event.data;
  if (req.type === "start") {
    ready ??= loadWasm(undefined, req.module);
    void ready.then((loaded) => {
      post(loaded.ok ? { type: "ready", startup: loaded.timing, module: loaded.module } : { type: "wasm-unavailable", message: loaded.message });
    });
    return;
  }
  const loading = ready ?? (ready = loadWasm());
  void loading.then(async (loaded) => {
    if (!loaded.ok) {
      post({ type: "error", id: req.id, error: { kind: "unavailable", line: 0, message: loaded.message } });
      return;
    }
    await handleCheck(req, loaded.check, post, timer);
  });
};
