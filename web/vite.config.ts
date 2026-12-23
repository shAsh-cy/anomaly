import { createReadStream, existsSync, statSync } from "node:fs";
import { resolve, sep } from "node:path";
import type { Connect, Plugin } from "vite";
import { defineConfig } from "vite";
import solid from "vite-plugin-solid";

/**
 * Test-only data: when ANOMALY_FIXTURE_DATA names a directory (or is "1",
 * meaning src/fixtures/data), the dev and preview servers answer /data/*
 * from it. Production builds never copy or embed these files.
 */
function fixtureDir(): string | null {
  const v = process.env.ANOMALY_FIXTURE_DATA;
  if (v === undefined || v === "" || v === "0") return null;
  return resolve(__dirname, v === "1" ? "src/fixtures/data" : v);
}

function fixtureData(): Plugin {
  const dir = fixtureDir();
  const serve: Connect.NextHandleFunction = (req, res, next) => {
    if (dir === null || req.url === undefined) return next();
    const path = decodeURIComponent(req.url.split("?")[0] ?? "");
    if (!path.startsWith("/data/")) return next();
    const file = resolve(dir, `.${path.slice("/data".length)}`);
    if (!file.startsWith(dir + sep) || !existsSync(file) || !statSync(file).isFile()) {
      res.statusCode = 404;
      res.end();
      return;
    }
    res.setHeader("Content-Type", "application/json");
    createReadStream(file).pipe(res);
  };
  return {
    name: "anomaly-fixture-data",
    configureServer(server) {
      server.middlewares.use(serve);
    },
    configurePreviewServer(server) {
      server.middlewares.use(serve);
    },
  };
}

/**
 * The dev server injects styles from JavaScript for hot reload, which the
 * strict policy forbids; relax style-src for `vite` (dev) only.
 */
function devCsp(): Plugin {
  return {
    name: "anomaly-dev-csp",
    apply: "serve",
    transformIndexHtml(html) {
      return html.replace("style-src 'self'", "style-src 'self' 'unsafe-inline'");
    },
  };
}

/**
 * The benchmark page (bench/overview.html) is built only for `make
 * bench-ui`, which sets ANOMALY_BENCH_PAGES=1.
 */
const benchPages = process.env.ANOMALY_BENCH_PAGES === "1";

export default defineConfig({
  plugins: [solid(), fixtureData(), devCsp()],
  appType: "mpa",
  worker: { format: "es" },
  build: {
    target: "es2022",
    assetsInlineLimit: 0,
    modulePreload: { polyfill: false },
    sourcemap: false,
    rollupOptions: {
      input: {
        main: resolve(__dirname, "index.html"),
        ...(benchPages ? { overview: resolve(__dirname, "bench/overview.html") } : {}),
      },
    },
  },
});
