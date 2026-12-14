// Print raw, gzip and brotli sizes of the files given as arguments.
// Usage: node web/scripts/size.mjs <file>... ; brotli uses quality 11.
import { readFileSync } from "node:fs";
import { basename } from "node:path";
import { brotliCompressSync, constants, gzipSync } from "node:zlib";

const files = process.argv.slice(2);
if (files.length === 0) {
  console.error("usage: node size.mjs <file>...");
  process.exit(2);
}
const kb = (n) => `${(n / 1024).toFixed(1)} KiB`;
let total = { raw: 0, gzip: 0, brotli: 0 };
for (const file of files) {
  const data = readFileSync(file);
  const gzip = gzipSync(data, { level: 9 }).length;
  const brotli = brotliCompressSync(data, {
    params: { [constants.BROTLI_PARAM_QUALITY]: 11 },
  }).length;
  total = { raw: total.raw + data.length, gzip: total.gzip + gzip, brotli: total.brotli + brotli };
  console.log(`${basename(file)}: raw ${kb(data.length)}, gzip ${kb(gzip)}, brotli ${kb(brotli)}`);
}
if (files.length > 1) {
  console.log(`total: raw ${kb(total.raw)}, gzip ${kb(total.gzip)}, brotli ${kb(total.brotli)}`);
}
