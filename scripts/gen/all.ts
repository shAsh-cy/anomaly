// Regenerate docs/PLANTED_BUGS.md, docs/BENCHMARKS.md, docs/theory/COMPLETENESS.md and
// web/public/data/*.json from the raw
// evidence under evidence/, then validate every data file's shape.
// Usage: node scripts/gen/all.ts [--check]   (--check only validates)
import { benchmarks } from "./benchmarks.ts";
import { completeness } from "./completeness.ts";
import { matrix } from "./matrix.ts";
import { planted } from "./planted.ts";
import { paper } from "./paper.ts";
import { readme } from "./readme.ts";
import { bench, elle, enumeration } from "./tables.ts";
import { validateAll } from "./validate.ts";

if (!process.argv.includes("--check")) {
  for (const gen of [planted, enumeration, bench, benchmarks, elle, matrix, completeness]) {
    for (const line of gen()) console.log(line);
  }
  for (const line of readme()) console.log(line);
  for (const line of paper()) console.log(line);
} else {
  for (const line of readme(true)) console.log(line);
  for (const line of paper(true)) console.log(line);
}
for (const f of validateAll()) console.log(`valid: web/public/data/${f}`);
