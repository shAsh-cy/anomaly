// Write the committed fuzz seed corpora under fuzz/seeds/<target>/.
//
// Sources are committed histories only: the web fixtures
// (web/src/fixtures/histories and the scenario files, which also hold
// reports), and the evidence histories under evidence/ in the current
// format version, each cut to its header and first operations so a seed
// stays small. Elle EDN and JSON
// seeds are the list-append item projection of the same cut histories
// (appends, inserts and item reads only). check_structured takes generator
// bytes, not histories, so its seeds are fixed pseudo-random bytes
// (MT19937 seeded with 20261215), and so are oracle_diff's, drawn next
// from the same generator. The string handling, JSON escaping and
// generator match the first version of this script, written in Python
// and removed (ADR 0001), so the seed files did not change in the port.
//
// Deterministic: the same repository gives the same files. Total size is
// capped (CAP_BYTES); the script fails if the cap is exceeded.
//
// Usage: node fuzz/seeds.ts
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { basename, dirname, join, relative } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT: string = join(dirname(fileURLToPath(import.meta.url)), "..");
const OUT: string = join(ROOT, "fuzz", "seeds");
const CAP_BYTES = 2 * 1024 * 1024;
const CUT_OPS = 24;
const PER_DIR = 6;

type Json = null | boolean | number | string | Json[] | { [k: string]: Json };
type Named = [name: string, text: string];
type ElleMop = [f: "append" | "r", key: number, value: Json];
type ElleOp = { kind: string; proc: Json; index: Json; mops: ElleMop[] };

function rel(...parts: string[]): string {
  return join(ROOT, ...parts);
}

function read(path: string): string {
  return readFileSync(path, "utf8");
}

/** Lines split at `\r\n`, `\n`, `\r` and the other Unicode line breaks. */
function splitLines(text: string): string[] {
  const lines = text.split(/\r\n|[\n\r\v\f\x1c\x1d\x1e\x85\u2028\u2029]/);
  if (lines.length > 0 && lines[lines.length - 1] === "") lines.pop();
  return lines;
}

function cut(text: string, ops: number = CUT_OPS): string {
  const lines = splitLines(text).filter((l) => l.trim() !== "");
  return lines.slice(0, ops + 1).join("\n") + "\n";
}

/** Visible entries of a directory, sorted; none if it does not exist. */
function list(dir: string): string[] {
  if (!existsSync(dir) || !statSync(dir).isDirectory()) return [];
  return readdirSync(dir)
    .filter((n) => !n.startsWith("."))
    .sort()
    .map((n) => join(dir, n));
}

/** Directories named `name` at any depth under `dir`, itself included. */
function dirsNamed(dir: string, name: string): string[] {
  const out: string[] = basename(dir) === name ? [dir] : [];
  for (const p of list(dir)) {
    if (statSync(p).isDirectory()) out.push(...dirsNamed(p, name));
  }
  return out;
}

/** The history format the reader accepts (ADR 0013). */
const FORMAT = 2;

/** Whether the header line of `text` names the current format version. */
function currentFormat(text: string): boolean {
  const first = splitLines(text)[0] ?? "";
  try {
    const h = JSON.parse(first) as Json;
    return isObject(h) && h["v"] === FORMAT;
  } catch {
    return false;
  }
}

function evidenceHistories(): Named[] {
  const out: Named[] = [];
  const dirs = [...dirsNamed(rel("evidence"), "histories").sort(), rel("evidence", "differential", "pg")];
  for (const d of dirs) {
    // Histories of an older format version are skipped until the
    // evidence is regenerated: the reader rejects them.
    const files = list(d).filter((f) => f.endsWith(".jsonl") && currentFormat(read(f)));
    // Spread the picks over the directory, deterministically.
    const step = Math.max(1, Math.floor(files.length / PER_DIR));
    const picked = files.filter((_, i) => i % step === 0).slice(0, PER_DIR);
    for (const f of picked) out.push([relative(ROOT, f), cut(read(f))]);
  }
  return out;
}

function isObject(v: Json | undefined): v is { [k: string]: Json } {
  return typeof v === "object" && v !== null && !Array.isArray(v);
}

/** `JSON.stringify` with every character outside printable ASCII escaped. */
function dumps(v: Json): string {
  return JSON.stringify(v).replace(
    /[\u007f-\uffff]/g,
    (c) => `\\u${c.charCodeAt(0).toString(16).padStart(4, "0")}`,
  );
}

function scenarios(): [Named[], Named[]] {
  const hist: Named[] = [];
  const reports: Named[] = [];
  const dir = rel("web", "src", "fixtures", "data", "scenarios");
  for (const f of list(dir).filter((p) => /^fx-.*\.json$/.test(basename(p)))) {
    const d = JSON.parse(read(f)) as Json;
    if (!isObject(d)) continue;
    const name = relative(ROOT, f);
    const h = d["history"];
    if (typeof h === "string") hist.push([name, h]);
    const r = d["report"];
    if (r !== undefined && r !== null) reports.push([name, dumps(r)]);
  }
  return [hist, reports];
}

function fixture(name: string): string {
  return read(rel("web", "src", "fixtures", "histories", name));
}

function num(v: Json | undefined): number {
  return typeof v === "number" ? v : 0;
}

/** List-append item projection: one event per parseable operation line. */
function elleOps(jsonl: string): ElleOp[] {
  const events: ElleOp[] = [];
  for (const line of splitLines(jsonl).slice(1)) {
    let op: Json;
    try {
      op = JSON.parse(line) as Json;
    } catch {
      continue;
    }
    if (!isObject(op)) continue;
    const mops: ElleMop[] = [];
    const txn = op["txn"];
    for (const m of Array.isArray(txn) ? txn : []) {
      if (!isObject(m)) continue;
      const key = num(m["tbl"]) * 1000 + num(m["id"]);
      const f = m["f"];
      if (f === "ap" || f === "ins" || f === "ups" || f === "mv") {
        mops.push(["append", key, m["tok"] ?? null]);
      } else if (f === "r") {
        mops.push(["r", key, m["out"] ?? null]);
      }
    }
    const kind = op["type"];
    events.push({
      kind: typeof kind === "string" ? kind : "invoke",
      proc: op["process"] ?? 0,
      index: op["index"] ?? 0,
      mops,
    });
  }
  return events;
}

/** A scalar as the first version printed it (`True`, `False`, `None`). */
function pyStr(v: Json): string {
  if (typeof v === "boolean") return v ? "True" : "False";
  if (typeof v === "number" || typeof v === "string") return String(v);
  return v === null ? "None" : dumps(v);
}

function ednValue(v: Json): string {
  if (v === null) return "nil";
  if (Array.isArray(v)) return "[" + v.map(ednValue).join(" ") + "]";
  return pyStr(v);
}

function toEdn(jsonl: string): string {
  const lines = elleOps(jsonl).map(({ kind, proc, index, mops }) => {
    const value = mops.map(([f, k, v]) => `[:${f} ${k} ${ednValue(v)}]`).join(" ");
    return `{:type :${kind}, :f :txn, :value [${value}], :process ${pyStr(proc)}, :index ${pyStr(index)}}`;
  });
  return lines.join("\n") + "\n";
}

function toJson(jsonl: string, array: boolean): string {
  const objs = elleOps(jsonl).map(({ kind, proc, index, mops }) =>
    dumps({ type: kind, f: "txn", value: mops, process: proc, index }),
  );
  return array ? "[" + objs.join(",\n") + "]\n" : objs.join("\n") + "\n";
}

function write(target: string, name: string, data: string | Uint8Array): void {
  const bytes = typeof data === "string" ? Buffer.from(data, "utf8") : Buffer.from(data);
  const d = join(OUT, target);
  mkdirSync(d, { recursive: true });
  const digest = createHash("sha1").update(bytes).digest("hex").slice(0, 12);
  writeFileSync(join(d, `${name}-${digest}`), bytes);
}

/** MT19937 with the seeding (`init_by_array`) and rejection sampling of
 * CPython's `random` module, so the byte seeds stay the same. */
class PyRandom {
  private readonly mt = new Uint32Array(624);
  private i = 624;

  constructor(seed: number) {
    this.initGenrand(19650218);
    const key = [seed >>> 0];
    let i = 1;
    let j = 0;
    for (let k = Math.max(624, key.length); k > 0; k--) {
      const prev = this.word(i - 1);
      const x = (prev ^ (prev >>> 30)) >>> 0;
      this.mt[i] = ((this.word(i) ^ Math.imul(x, 1664525)) + (key[j] ?? 0) + j) >>> 0;
      i++;
      j++;
      if (i >= 624) {
        this.mt[0] = this.word(623);
        i = 1;
      }
      if (j >= key.length) j = 0;
    }
    for (let k = 623; k > 0; k--) {
      const prev = this.word(i - 1);
      const x = (prev ^ (prev >>> 30)) >>> 0;
      this.mt[i] = ((this.word(i) ^ Math.imul(x, 1566083941)) - i) >>> 0;
      i++;
      if (i >= 624) {
        this.mt[0] = this.word(623);
        i = 1;
      }
    }
    this.mt[0] = 0x80000000;
  }

  private word(i: number): number {
    return this.mt[i] ?? 0;
  }

  private initGenrand(s: number): void {
    this.mt[0] = s >>> 0;
    for (let i = 1; i < 624; i++) {
      const prev = this.word(i - 1);
      this.mt[i] = (Math.imul(1812433253, (prev ^ (prev >>> 30)) >>> 0) + i) >>> 0;
    }
    this.i = 624;
  }

  private next(): number {
    if (this.i >= 624) {
      for (let k = 0; k < 624; k++) {
        const y = ((this.word(k) & 0x80000000) | (this.word((k + 1) % 624) & 0x7fffffff)) >>> 0;
        this.mt[k] = (this.word((k + 397) % 624) ^ (y >>> 1) ^ (y & 1 ? 0x9908b0df : 0)) >>> 0;
      }
      this.i = 0;
    }
    let y = this.word(this.i++);
    y ^= y >>> 11;
    y = (y ^ ((y << 7) & 0x9d2c5680)) >>> 0;
    y = (y ^ ((y << 15) & 0xefc60000)) >>> 0;
    return (y ^ (y >>> 18)) >>> 0;
  }

  /** A uniform integer in `0..n`, for `n` below 2^32. */
  below(n: number): number {
    const k = n.toString(2).length;
    for (;;) {
      const r = this.next() >>> (32 - k);
      if (r < n) return r;
    }
  }

  choice<T>(seq: readonly T[]): T {
    const v = seq[this.below(seq.length)];
    if (v === undefined) throw new Error("choice from an empty list");
    return v;
  }
}

function sizes(dir: string): [count: number, bytes: number] {
  let count = 0;
  let bytes = 0;
  for (const p of list(dir)) {
    if (statSync(p).isDirectory()) {
      const [c, b] = sizes(p);
      count += c;
      bytes += b;
    } else {
      count += 1;
      bytes += statSync(p).size;
    }
  }
  return [count, bytes];
}

function main(): number {
  rmSync(OUT, { recursive: true, force: true });
  const [scen, reports] = scenarios();
  const histories: Named[] = [
    ["valid", fixture("valid.jsonl")],
    ["malformed", fixture("malformed.jsonl")],
    ...scen,
    ...evidenceHistories(),
  ];
  const ednFixture = fixture("elle.edn");
  const two = (i: number): string => String(i).padStart(2, "0");

  histories.forEach(([, h], i) => {
    write("history_jsonl", `h${two(i)}`, h);
    write("wasm_api", `h${two(i)}`, h);
  });
  histories.slice(0, 12).forEach(([, h], i) => {
    write("wasm_api", `o${two(i)}`, '{"models":["serializable"],"step_budget":100}\0' + h);
  });
  reports.forEach(([, r], i) => {
    write("wasm_api", `r${two(i)}`, r);
  });

  write("elle_edn", "fixture", ednFixture);
  write("wasm_api", "edn-fixture", ednFixture);
  histories.forEach(([, h], i) => {
    const edn = toEdn(h);
    const js = toJson(h, i % 3 === 0);
    write("elle_edn", `e${two(i)}`, edn);
    write("elle_json", `j${two(i)}`, js);
    if (i < 8) {
      write("wasm_api", `e${two(i)}`, edn);
      write("wasm_api", `j${two(i)}`, js);
    }
  });

  const rng = new PyRandom(20261215);
  for (let i = 0; i < 32; i++) {
    const n = rng.choice([16, 64, 128, 256, 512]);
    const bytes = new Uint8Array(n);
    for (let b = 0; b < n; b++) bytes[b] = rng.below(256);
    write("check_structured", `b${two(i)}`, bytes);
  }
  // oracle_diff decodes at most a few hundred bytes; drawn after the
  // check_structured seeds so those stay the same.
  for (let i = 0; i < 32; i++) {
    const n = rng.choice([8, 32, 64, 128, 192]);
    const bytes = new Uint8Array(n);
    for (let b = 0; b < n; b++) bytes[b] = rng.below(256);
    write("oracle_diff", `d${two(i)}`, bytes);
  }

  const [count, total] = sizes(OUT);
  console.log(`fuzz seeds: ${count} files, ${total} bytes in ${relative(ROOT, OUT)}`);
  if (total > CAP_BYTES) {
    console.error(`seed corpus exceeds the cap of ${CAP_BYTES} bytes`);
    return 1;
  }
  return 0;
}

process.exitCode = main();
