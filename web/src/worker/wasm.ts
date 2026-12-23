/**
 * Load the `wasm-bindgen` output from `src/wasm/` (built by
 * `web/scripts/build-wasm.sh`, git-ignored). `import.meta.glob` keeps the
 * build working when the module has not been built: the loader lists are
 * then empty and the page shows "WASM unavailable".
 *
 * Start-up is split in two so that it happens once per page load: the
 * module is compiled with `WebAssembly.compileStreaming` (fetch and compile
 * overlap), then instantiated. A worker started again after a cancel gets
 * the compiled module and only instantiates it.
 */
import type { CheckFn } from "./engine";

export interface WasmModule {
  default: (init?: unknown) => Promise<unknown>;
  check: CheckFn;
}

/** Start-up timings in milliseconds, measured in the worker. */
export interface StartupTiming {
  /** Fetch and streaming compile; 0 when a compiled module was reused. */
  compileMs: number;
  /** Instantiation of the compiled module. */
  instantiateMs: number;
  /** Fetch, compile and instantiate. */
  totalMs: number;
  /** False when the module came compiled from an earlier worker. */
  compiled: boolean;
}

export type WasmLoad =
  | { ok: true; check: CheckFn; module: WebAssembly.Module; timing: StartupTiming }
  | { ok: false; message: string };

type Loader = () => Promise<unknown>;

export interface WasmLoaders {
  /** The `wasm-bindgen` glue module. */
  glue: Record<string, Loader>;
  /** The URL of the `.wasm` binary. */
  binary: Record<string, Loader>;
}

const defaultLoaders: WasmLoaders = {
  glue: import.meta.glob("../wasm/anomaly_wasm.js"),
  binary: import.meta.glob("../wasm/anomaly_wasm_bg.wasm", { query: "?url", import: "default" }),
};

/** What compiling needs from the environment, injectable for tests. */
export interface CompileEnv {
  fetch: (url: string) => Promise<Response>;
  compileStreaming: (source: Promise<Response>) => Promise<WebAssembly.Module>;
  compile: (bytes: ArrayBuffer) => Promise<WebAssembly.Module>;
  now: () => number;
}

const defaultEnv = (): CompileEnv => ({
  fetch: (url) => fetch(url),
  compileStreaming: (source) => WebAssembly.compileStreaming(source),
  compile: (bytes) => WebAssembly.compile(bytes),
  now: () => performance.now(),
});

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

/**
 * Compile the binary at `url`. Streaming compilation needs the server to
 * send `application/wasm`; without it, the bytes are compiled after the
 * download.
 */
export async function compileModule(url: string, env: CompileEnv): Promise<WebAssembly.Module> {
  const response = env.fetch(url);
  try {
    return await env.compileStreaming(response);
  } catch (e) {
    const r = await response;
    if (!r.ok) throw new Error(`fetching the module failed with status ${r.status}`, { cause: e });
    if (r.headers.get("Content-Type") === "application/wasm") throw e;
    return env.compile(await (await env.fetch(url)).arrayBuffer());
  }
}

/**
 * Load the glue, compile the module (unless `given` is a compiled module)
 * and instantiate it.
 */
export async function loadWasm(
  loaders: WasmLoaders = defaultLoaders,
  given: WebAssembly.Module | null = null,
  env: CompileEnv = defaultEnv(),
): Promise<WasmLoad> {
  const loadGlue = Object.values(loaders.glue)[0];
  const loadUrl = Object.values(loaders.binary)[0];
  if (loadGlue === undefined || loadUrl === undefined) {
    return { ok: false, message: "This build does not include the WebAssembly checker." };
  }
  try {
    const t0 = env.now();
    const [mod, url] = await Promise.all([loadGlue(), given === null ? loadUrl() : Promise.resolve("")]);
    if (!isWasmModule(mod)) return { ok: false, message: "The WebAssembly module has an unexpected shape." };
    if (given === null && typeof url !== "string") return { ok: false, message: "The WebAssembly module has no URL." };
    const module = given ?? (await compileModule(String(url), env));
    const t1 = env.now();
    await mod.default({ module_or_path: module });
    const t2 = env.now();
    const timing: StartupTiming = {
      compileMs: given === null ? t1 - t0 : 0,
      instantiateMs: t2 - t1,
      totalMs: t2 - t0,
      compiled: given === null,
    };
    return { ok: true, check: mod.check, module, timing };
  } catch (e) {
    const detail = e instanceof Error ? e.message : String(e);
    return { ok: false, message: `The WebAssembly checker could not start: ${detail}` };
  }
}
