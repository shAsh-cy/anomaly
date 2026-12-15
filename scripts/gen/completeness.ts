// web/public/data/completeness.json and docs/theory/COMPLETENESS.md from
// evidence/completeness/completeness.json, written by
// `anomaly completeness > evidence/completeness/completeness.json`.
// The evidence file's shape is checked first; any mismatch throws.
import { type Json, type Obj, generatedAt, n, o, pct, readObj, rel, table, writeJson, writeText } from "./lib.ts";

const SELF = "node scripts/gen/all.ts";
const EVIDENCE = "evidence/completeness/completeness.json";

function fail(msg: string): never {
  throw new Error(`${EVIDENCE}: ${msg}`);
}

function count(v: Json | undefined, what: string): number {
  const x = n(v);
  if (x === null || !Number.isInteger(x) || x < 0) fail(`${what}: expected a count`);
  return x;
}

function str(v: Json | undefined, what: string, allowed?: string[]): string {
  if (typeof v !== "string" || v === "") fail(`${what}: expected a string`);
  if (allowed !== undefined && !allowed.includes(v)) fail(`${what}: unexpected ${v}`);
  return v;
}

function arr(v: Json | undefined, what: string): Json[] {
  if (!Array.isArray(v)) fail(`${what}: expected an array`);
  return v;
}

interface ModelRow { model: string; oracle: number; also: number; missed: number; tooLarge: number }
interface Miss { model: string; witness: string; cause: string; count: number }
interface WitnessRow { witness: string; oracle: number; missed: number }
interface ShapeRow { cause: string; shape: string; count: number }
interface SetRow {
  name: string; source: string; histories: number;
  models: ModelRow[]; missed: Miss[]; witness: WitnessRow[]; shapes: ShapeRow[];
}

function parseSet(v: Json, where: string, models: string[], witnesses: string[], causes: string[]): SetRow {
  const x = o(v);
  const ms = arr(x["models"], `${where}.models`).map((m, i): ModelRow => {
    const r = o(m);
    const w = `${where}.models[${i}]`;
    const row = {
      model: str(r["model"], `${w}.model`, models),
      oracle: count(r["oracle_inconsistent"], `${w}.oracle_inconsistent`),
      also: count(r["checker_also"], `${w}.checker_also`),
      missed: count(r["missed"], `${w}.missed`),
      tooLarge: count(r["oracle_too_large"], `${w}.oracle_too_large`),
    };
    if (row.also + row.missed !== row.oracle) fail(`${w}: checker_also + missed != oracle_inconsistent`);
    return row;
  });
  if (ms.map((m) => m.model).join() !== models.join()) fail(`${where}.models: expected every model in order`);
  const missed = arr(x["missed"], `${where}.missed`).map((m, i): Miss => {
    const r = o(m);
    const w = `${where}.missed[${i}]`;
    return {
      model: str(r["model"], `${w}.model`, models),
      witness: str(r["witness"], `${w}.witness`, witnesses),
      cause: str(r["cause"], `${w}.cause`, causes),
      count: count(r["count"], `${w}.count`),
    };
  });
  for (const m of ms) {
    const sum = missed.filter((r) => r.model === m.model).reduce((t, r) => t + r.count, 0);
    if (sum !== m.missed) fail(`${where}: misses by cause for ${m.model} sum to ${sum}, not ${m.missed}`);
  }
  const witness = arr(x["by_witness"], `${where}.by_witness`).map((m, i): WitnessRow => {
    const r = o(m);
    const w = `${where}.by_witness[${i}]`;
    return {
      witness: str(r["witness"], `${w}.witness`, witnesses),
      oracle: count(r["oracle_inconsistent"], `${w}.oracle_inconsistent`),
      missed: count(r["missed"], `${w}.missed`),
    };
  });
  const shapes = arr(x["shapes"], `${where}.shapes`).map((m, i): ShapeRow => {
    const r = o(m);
    const w = `${where}.shapes[${i}]`;
    return {
      cause: str(r["cause"], `${w}.cause`, causes),
      shape: str(r["shape"], `${w}.shape`),
      count: count(r["count"], `${w}.count`),
    };
  });
  return {
    name: str(x["name"], `${where}.name`),
    source: str(x["source"], `${where}.source`, ["synthetic", "refdb"]),
    histories: count(x["histories"], `${where}.histories`),
    models: ms,
    missed,
    witness,
    shapes,
  };
}

function setJson(r: SetRow): Obj {
  const byCause = new Map<string, number>();
  for (const m of r.missed) byCause.set(m.cause, (byCause.get(m.cause) ?? 0) + m.count);
  return {
    name: r.name,
    source: r.source,
    histories: r.histories,
    models: r.models.map((m) => ({
      model: m.model,
      oracle_inconsistent: m.oracle,
      missed: m.missed,
      oracle_too_large: m.tooLarge,
      completeness: m.oracle === 0 ? null : Math.round((m.also / m.oracle) * 10000) / 10000,
    })),
    by_witness: r.witness.map((w) => ({ witness: w.witness, oracle_inconsistent: w.oracle, missed: w.missed })),
    by_cause: [...byCause.entries()].map(([cause, c]) => ({ cause, missed: c })),
    missed: r.missed.map((m) => ({ model: m.model, witness: m.witness, cause: m.cause, count: m.count })),
  };
}

const short: Record<string, string> = {
  "read-uncommitted": "RU",
  "read-committed": "RC",
  "repeatable-read": "RR",
  "snapshot-isolation": "SI",
  serializable: "SER",
  "strong-session-snapshot-isolation": "SS-SI",
  "strong-session-serializable": "SS-SER",
  "strict-serializable": "strict",
};

function doc(cmd: string, sets: SetRow[], totals: SetRow[], models: string[], causes: string[]): string {
  const cell = (m: ModelRow): string => (m.oracle === 0 ? "n/a" : `${pct(m.also, m.oracle)} (${m.missed})`);
  const all = [...sets, ...totals];
  const perModel = table(
    ["Set", "Source", "Histories", ...models.map((m) => short[m] ?? m)],
    all.map((r) => [r.name, r.source, String(r.histories), ...r.models.map(cell)]),
  );
  const perCause = table(
    ["Set", ...causes],
    all.map((r) => [
      r.name,
      ...causes.map((c) => String(r.missed.filter((m) => m.cause === c).reduce((t, m) => t + m.count, 0))),
    ]),
  );
  const witnesses = [...new Set(all.flatMap((r) => r.witness.map((w) => w.witness)))];
  const perWitness = table(
    ["Witness", ...totals.map((t) => `${t.name}: oracle pairs`), ...totals.map((t) => `${t.name}: missed`)],
    witnesses.map((w) => [
      w,
      ...totals.map((t) => String(t.witness.find((x) => x.witness === w)?.oracle ?? 0)),
      ...totals.map((t) => String(t.witness.find((x) => x.witness === w)?.missed ?? 0)),
    ]),
  );
  const crossRows: string[][] = [];
  for (const t of totals) {
    for (const c of causes) {
      for (const w of witnesses) {
        const k = t.missed.filter((m) => m.cause === c && m.witness === w).reduce((x, m) => x + m.count, 0);
        if (k > 0) crossRows.push([t.name, c, w, String(k)]);
      }
    }
  }
  const shapes = table(
    ["Set", "Cause", "Shape: kinds, then outcomes", "Misses"],
    totals.flatMap((t) => t.shapes.map((x) => [t.name, x.cause, `\`${x.shape.replaceAll("|", "\\|")}\``, String(x.count)])),
  );
  return [
    "# Completeness of the checker against the oracle",
    "",
    `Generated by \`${SELF}\` from \`${EVIDENCE}\`, written by \`${cmd}\`. Do not edit by hand.`,
    "",
    "A miss is a history and a model that the brute-force oracle rules out and the checker does not",
    "(it says consistent or unknown). Misses are not soundness violations: the checker may say less",
    "than the oracle, never more. Method: `crates/anomaly-oracle-brute/src/completeness.rs`.",
    "",
    "- Witness class: the phenomenon proscribed by the weakest model the oracle rules out (models in",
    "  the order of the columns below), or `no-completion` when no completion explains the recorded",
    "  results under any model's read rules. A history has one class; it counts once per model.",
    "- Cause, the first that applies: `unrealisable` (no completion explains the results);",
    "  `info-transaction` (the checker rules the model out in every resolution of the `info` and",
    "  unfinished transactions, at most 4, into `ok` or `fail`); `strict-internal` (above",
    "  read-uncommitted, a committed read after own writes shows another token after the first own",
    "  token, or another `attr`: the rule ADR 0012 relaxed); `h4-range` (a write nobody observed, of a",
    "  transaction that did not fail, on a table a committed predicate read or aggregate reads);",
    "  `unobserved-write` (such a write on another table); `other`. The first two are counterfactual",
    "  tests; the next three are shapes, which say where a miss sits, not that removing the feature",
    "  would recover it.",
    "- `refdb` holds every distinct history of every execution of the five exploration programs of",
    "  `anomaly-refdb` (3 transactions of 3 micro-operations) at every engine level; the other sets",
    "  are synthetic (`ENUMERATION.md`).",
    "",
    "## Completeness per model",
    "",
    "Share of oracle-inconsistent pairs the checker also rules out, and the number missed.",
    "",
    perModel,
    "## Misses by cause",
    "",
    perCause,
    "## Witness classes",
    "",
    perWitness,
    "## Misses by cause and witness",
    "",
    table(["Totals", "Cause", "Witness", "Misses"], crossRows),
    "## Most frequent shapes per cause",
    "",
    shapes,
  ].join("\n");
}

/** completeness.json and COMPLETENESS.md. */
export function completeness(): string[] {
  const r = readObj(rel(EVIDENCE));
  if (r === null) return [`${EVIDENCE} missing: completeness.json not written`];
  if (n(r["v"]) !== 1) fail("v: expected 1");
  const cmd = str(r["generated_by"], "generated_by");
  const models = arr(r["models"], "models").map((m, i) => str(m, `models[${i}]`));
  const witnesses = arr(r["witnesses"], "witnesses").map((m, i) => str(m, `witnesses[${i}]`));
  const causes = arr(r["causes"], "causes").map((m, i) => str(m, `causes[${i}]`));
  if (models.length !== 8) fail("models: expected 8");
  const sets = arr(r["sets"], "sets").map((v, i) => parseSet(v, `sets[${i}]`, models, witnesses, causes));
  const totals = arr(r["totals"], "totals").map((v, i) => parseSet(v, `totals[${i}]`, models, witnesses, causes));
  for (const t of totals) {
    const parts = sets.filter((x) => x.source === t.source);
    if (parts.reduce((x, p) => x + p.histories, 0) !== t.histories) fail(`totals ${t.name}: histories do not add up`);
  }
  writeJson(rel("web/public/data/completeness.json"), {
    v: 1,
    generated_by: `${cmd} > ${EVIDENCE}; ${SELF}`,
    generated_at: generatedAt(),
    models,
    causes,
    sets: sets.map(setJson),
    totals: totals.map(setJson),
  });
  writeText(rel("docs/theory/COMPLETENESS.md"), doc(cmd, sets, totals, models, causes));
  return ["web/public/data/completeness.json", "docs/theory/COMPLETENESS.md"];
}
