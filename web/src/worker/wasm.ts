/**
 * Load the `wasm-bindgen` output from `src/wasm/` (built by
 * `web/scripts/build-wasm.sh`, git-ignored). `import.meta.glob` keeps the
 * build working when the module has not been built: the loader list is
 * then empty and the page shows "WASM unavailable".
 */
import type { CheckFn } from "./engine";

export interface WasmModule {
  default: (init?: unknown) => Promise<unknown>;
  check: CheckFn;
}

export type WasmLoad = { ok: true; check: CheckFn } | { ok: false; message: string };

type Loader = () => Promise<unknown>;

const modules: Record<string, Loader> = import.meta.glob("../wasm/anomaly_wasm.js");

function isWasmModule(m: unknown): m is WasmModule {
  return (
    typeof m === "object" &&
    m !== null &&
    "default" in m &&
    typeof m.default === "function" &&
    "check" in m &&
    typeof m.check === "function"
  );
}

export async function loadWasm(loaders: Record<string, Loader> = modules): Promise<WasmLoad> {
  const load = Object.values(loaders)[0];
  if (load === undefined) {
    return { ok: false, message: "This build does not include the WebAssembly checker." };
  }
  try {
    const mod = await load();
    if (!isWasmModule(mod)) return { ok: false, message: "The WebAssembly module has an unexpected shape." };
    await mod.default();
    return { ok: true, check: mod.check };
  } catch (e) {
    const detail = e instanceof Error ? e.message : String(e);
    return { ok: false, message: `The WebAssembly checker could not start: ${detail}` };
  }
}
