// Measure the two wasm-opt variants built by wasm-opt-compare.sh: sizes,
// and per history one first check and WARM warm checks of one instance,
// alternating the variants round by round so both see the same load.
// Usage: node wasm-opt-compare.mjs <out.json> <wasm-opt version> <O3 dir> <Oz dir> <history>...
import { readFileSync, writeFileSync, mkdirSync } from "node:fs";
import { cpus, totalmem } from "node:os";
import { basename, dirname, join, relative } from "node:path";
import { pathToFileURL } from "node:url";
import { brotliCompressSync, constants, gzipSync } from "node:zlib";

const [out, version, o3, oz, ...histories] = process.argv.slice(2);
const ROUNDS = 6;
const WARM = 4;
const root = process.cwd();

function sizes(file) {
  const data = readFileSync(file);
  return {
    raw_bytes: data.length,
    gzip_bytes: gzipSync(data, { level: 9 }).length,
    brotli_bytes: brotliCompressSync(data, { params: { [constants.BROTLI_PARAM_QUALITY]: 11 } }).length,
  };
}

async function load(dir) {
  const glue = await import(pathToFileURL(join(dir, "anomaly_wasm.js")).href);
  const t0 = performance.now();
  const module = new WebAssembly.Module(readFileSync(join(dir, "anomaly_wasm_bg.wasm")));
  const t1 = performance.now();
  glue.initSync({ module });
  return { check: glue.check, compile_ms: t1 - t0 };
}

const lowerMedian = (xs) => [...xs].sort((a, b) => a - b)[Math.floor((xs.length - 1) / 2)];
const options = JSON.stringify({ max_bytes: 1_000_000_000 });

// Each variant gets one instance (initSync caches it per glue module), so a
// round is: a first check is only first once per variant; warm checks follow.
const variants = [];
for (const [name, dir] of [["O3", o3], ["Oz", oz]]) {
  const v = await load(dir);
  variants.push({ name, dir, ...v, ...sizes(join(dir, "anomaly_wasm_bg.wasm")), first: {}, warm: {} });
}
// Compile time again, COMPILES times per variant with the order alternating,
// because the first compile in a process also pays for warming up V8. V8
// compiles WebAssembly functions lazily, so this times decoding and
// validation; code generation is paid inside the first check.
const COMPILES = 7;
for (const v of variants) v.compiles = [];
for (let i = 0; i < COMPILES; i++) {
  for (const v of i % 2 === 0 ? variants : [...variants].reverse()) {
    const bytes = readFileSync(join(v.dir, "anomaly_wasm_bg.wasm"));
    const t = performance.now();
    new WebAssembly.Module(bytes);
    v.compiles.push(performance.now() - t);
  }
}
for (const v of variants) v.compile_ms = lowerMedian(v.compiles);
const texts = histories.map((h) => ({ name: basename(h), path: h, text: readFileSync(h, "utf8") }));
for (const v of variants) {
  for (const h of texts) {
    const t = performance.now();
    v.check(h.text, options);
    v.first[h.name] = performance.now() - t;
    v.warm[h.name] = [];
  }
}
for (let round = 0; round < ROUNDS; round++) {
  // Alternate which variant goes first, so neither always runs after the other.
  for (const v of round % 2 === 0 ? variants : [...variants].reverse()) {
    for (const h of texts) {
      for (let i = 0; i < WARM; i++) {
        const t = performance.now();
        v.check(h.text, options);
        v.warm[h.name].push(performance.now() - t);
      }
    }
  }
}
const result = {
  generated_by: "web/scripts/wasm-opt-compare.sh",
  generated_at: new Date().toISOString(),
  machine: `${cpus().length} CPUs, ${Math.floor(totalmem() / 1024 ** 3)} GiB RAM, shared host`,
  runtime: `Node ${process.version} (V8 ${process.versions.v8})`,
  optimiser: version,
  load_average: readFileSync("/proc/loadavg", "utf8").split(" ").slice(0, 3).join(" "),
  method: `compile: lower median of ${COMPILES} synchronous compiles per variant, order alternating (V8 compiles functions lazily, so code generation falls in the first check); per variant one instance; per history one first check (O3 before Oz), then ${ROUNDS} rounds of ${WARM} warm checks per history, the variant that goes first alternating by round; lower median of the warm checks`,
  histories: texts.map((h) => ({ history: h.path.startsWith(root) ? relative(root, h.path) : h.name, ops: h.text.split("\n").filter((l) => l.trim() !== "").length - 1 })),
  variants: variants.map((v) => ({
    level: `-${v.name}`,
    raw_bytes: v.raw_bytes,
    gzip_bytes: v.gzip_bytes,
    brotli_bytes: v.brotli_bytes,
    compile_ms: v.compile_ms,
    compile_runs_ms: v.compiles,
    checks: texts.map((h) => ({ history: h.name, first_ms: v.first[h.name], warm_median_ms: lowerMedian(v.warm[h.name]), warm_ms: v.warm[h.name] })),
  })),
};
mkdirSync(dirname(out), { recursive: true });
writeFileSync(out, JSON.stringify(result, null, 2) + "\n");
for (const v of result.variants) {
  console.log(`${v.level}: raw ${v.raw_bytes}, brotli ${v.brotli_bytes}, compile ${v.compile_ms.toFixed(1)} ms`);
  for (const c of v.checks) console.log(`  ${c.history}: first ${c.first_ms.toFixed(1)} ms, warm ${c.warm_median_ms.toFixed(1)} ms`);
}
