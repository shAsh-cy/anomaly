# 0029 The WASM checker is compiled once per page load

Status: accepted (Fix 1, workstream X4)

## Context

The browser benchmark measured the WASM checker at 17.02 times native
time on a 402-operation history, against a target of 3 times. Each run
started a fresh page, so the WASM code ran in V8's baseline tier and the
measured call included work that is not checking. The worker also fetched,
compiled and instantiated the module again after every cancelled check,
because cancelling terminates the worker.

## Decision

- One checker client is shared by the app (`web/src/worker/client.ts`).
  `main.tsx` starts it with `requestIdleCallback` (2 s timeout) after the
  first render; the Check your own view starts it at once if it is opened
  first.
- The worker compiles with `WebAssembly.compileStreaming` (the wasm-bindgen
  glue loads in parallel), instantiates the compiled module, keeps the
  instance for every check, and sends the `WebAssembly.Module` to the page.
  A worker started after a cancel receives that module and only
  instantiates it. A server that does not send `application/wasm` falls
  back to compiling the downloaded bytes.
- The worker times start-up (fetch and compile, instantiate) and every
  `check` call, and counts checks per instance. The view prints both; the
  numbers are also data attributes, which `make bench-ui` reads.
- Three timings are published separately: start-up, the first check of an
  instance, and warm checks (the second and later checks of the same
  instance). The "within 3 times native" target applies to warm checks.
  Start-up has its own budget: 150 ms with 4x CPU throttling.

## Measuring start-up under throttling

Chromium applies `Emulation.setCPUThrottlingRate` to pages only; sent to a
worker target it answers "Operation is only supported for pages, not
workers" (checked with Playwright's Chromium on 2026-12-15). The app's
worker therefore runs at full speed while its page is throttled. The
benchmark records both the worker's own start-up and the same steps on
the throttled page's main thread, and judges the 150 ms budget on the
main-thread figure, the stricter of the two.

## Consequences

The first check after start-up still runs in V8's baseline tier and is
reported with its own ratio, without a target. A crashed worker loses the
instance; the next worker compiles again unless the module had already
been received.
