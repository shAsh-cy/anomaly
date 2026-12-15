import { defineConfig } from "@playwright/test";

/**
 * Browser performance run (`e2e/perf.bench.ts`), started by
 * `scripts/gate/bench-ui.sh`. One worker, one Chromium project, against
 * `vite preview` of a production build with the generated data in
 * public/data/ (no fixtures), with the benchmark page bench/overview.html
 * (ANOMALY_BENCH_PAGES=1). The normal end-to-end config does not match the
 * perf file.
 */
const port = Number(process.env.ANOMALY_PERF_PORT ?? 4190);
// The generated histories are served from the build output through a link,
// so that Playwright does not hold the 1,000,000-operation file in memory.
const data = process.env.ANOMALY_PERF_DATA;
const link = data === undefined ? "" : ` && mkdir -p dist/__bench && ln -sfn '${data.replace(/'/g, "'\\''")}' dist/__bench/h`;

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
    // dist-prod: the production build, measured for the initial JavaScript;
    // dist: the same plus the benchmark page and dist/__bench/h, a link to
    // $ANOMALY_PERF_DATA, served.
    command: `npx vite build --outDir dist-prod --emptyOutDir && ANOMALY_BENCH_PAGES=1 npx vite build${link} && npx vite preview --host 127.0.0.1 --port ${port} --strictPort`,
    url: `http://127.0.0.1:${port}/`,
    reuseExistingServer: false,
    timeout: 240_000,
    stdout: "ignore",
  },
});
