import { defineConfig } from "@playwright/test";

/**
 * End-to-end tests against `vite preview` of a production build. Fixture
 * data is served at /data/ by the preview server only because
 * ANOMALY_FIXTURE_DATA is set for the preview command; the build itself
 * contains no fixtures. Run through scripts/pw-env.sh on hosts that lack
 * Chromium's shared libraries.
 */
const port = Number(process.env.ANOMALY_E2E_PORT ?? 4183);
const build = process.env.ANOMALY_E2E_SKIP_BUILD === "1" ? "" : "npx vite build && ";

const viewports = [
  { name: "1440", width: 1440, height: 900 },
  { name: "1366", width: 1366, height: 768 },
  { name: "390", width: 390, height: 844 },
] as const;
const themes = ["light", "dark"] as const;

export default defineConfig({
  testDir: "e2e",
  outputDir: "test-results",
  fullyParallel: true,
  workers: process.env.CI === undefined ? 3 : 2,
  retries: 0,
  reporter: [["list"]],
  timeout: 30_000,
  use: {
    baseURL: `http://127.0.0.1:${port}`,
    trace: "off",
    screenshot: "off",
  },
  projects: viewports.flatMap((v) =>
    themes.map((t) => ({
      name: `${v.name}-${t}`,
      use: {
        viewport: { width: v.width, height: v.height },
        colorScheme: t,
        isMobile: v.width < 500,
        hasTouch: v.width < 500,
      },
    })),
  ),
  webServer: {
    command: `${build}ANOMALY_FIXTURE_DATA=1 npx vite preview --host 127.0.0.1 --port ${port} --strictPort`,
    url: `http://127.0.0.1:${port}/`,
    reuseExistingServer: false,
    timeout: 240_000,
    stdout: "ignore",
  },
});
