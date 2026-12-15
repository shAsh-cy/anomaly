import { defineConfig } from "@playwright/test";

/**
 * Browser performance run (`e2e/perf.bench.ts`), started by
 * `scripts/gate/bench-ui.sh`. One worker, one Chromium project, against
 * `vite preview` of a production build with the generated data in
 * public/data/ (no fixtures). The normal end-to-end config does not match
 * the perf file.
 */
const port = Number(process.env.ANOMALY_PERF_PORT ?? 4190);

export default defineConfig({
  testDir: "e2e",
  testMatch: "perf.bench.ts",
  outputDir: "test-results/perf",
  workers: 1,
  retries: 0,
  reporter: [["list"]],
  use: {
    baseURL: `http://127.0.0.1:${port}`,
    trace: "off",
    screenshot: "off",
  },
  projects: [{ name: "chromium-perf" }],
  webServer: {
    command: `npx vite build && npx vite preview --host 127.0.0.1 --port ${port} --strictPort`,
    url: `http://127.0.0.1:${port}/`,
    reuseExistingServer: false,
    timeout: 240_000,
    stdout: "ignore",
  },
});
